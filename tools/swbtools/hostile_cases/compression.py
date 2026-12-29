"""Compression streams and `console` (M25 step 3a, ADR 0058): decompression bombs that nobody
reads and that a page reads, endless input of a compression stream, writes that nobody waits for,
and the state of `console` (labels, timers, groups, large and cyclic objects). The cases keep the
prefix `streams-`; they are in a file of their own because the M22 exit test pins the cases of
`streams.py`."""

from swbtools.hostile_cases.core import Page, case, doc, real_run

JS = real_run(500)
LONG = real_run(3000)


def page(script: str) -> Page:
    return Page(doc(f"<p>streams</p><script>{script}</script>"))


# A page that makes the data of a decompression bomb: one block of fixed Huffman codes (RFC 1951
# section 3.2.6) with a zero byte and then matches of length 258 at distance 1, so 13 bytes give
# 2064 bytes (the bit pattern repeats every 13 bytes from the third byte on, so the page makes the
# rest of the data by doubling a copy; an input of 8 MiB gives 1.3 GiB). The block does not end,
# so the stream waits for more input after the last byte.
BOMB = (
    "function bomb(size) { const w = []; let acc = 0, n = 0;"
    " const put = (bit) => { acc |= bit << n; n++; if (n === 8) { w.push(acc); acc = 0; n = 0; } };"
    " const huff = (code, len) => { for (let i = len - 1; i >= 0; i--) put((code >> i) & 1); };"
    " put(1); put(1); put(0); huff(0x30, 8);"
    " for (let i = 0; i < 17; i++) { huff(0xC5, 8); huff(0, 5); }"
    " const out = new Uint8Array(size); out.set(w.slice(0, 28));"
    " let filled = 28; while (filled < size) { const n = Math.min(filled - 2, size - filled);"
    " out.copyWithin(filled, 2, 2 + n); filled += n; } return out; }"
)


@case(
    "A decompression bomb (8 MiB that expand to 1.3 GiB) written to a `DecompressionStream` that "
    "nobody reads: the stream makes one chunk of 64 KiB and waits for its reader, so the memory "
    "stays small (ADR 0058 section 8)",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=600,
    expect_log="bomb held",
)
def streams_decompression_bomb_unread() -> Page:
    return page(
        BOMB
        + " const s = new DecompressionStream('deflate-raw'); const w = s.writable.getWriter();"
        " w.write(bomb(8 << 20)); setTimeout(() => console.warn('bomb held'), 1500);"
    )


@case(
    "A decompression bomb (8 MiB that expand to 1.3 GiB) read to the end in chunks of 64 KiB: "
    "the chunks are made as they are read, the memory stays small and the page stays usable "
    "(ADR 0058 section 8)",
    swb_args=real_run(20000),
    time_limit_s=40,
    rss_limit_mib=600,
    expect_log="bomb read 1331852503",
)
def streams_decompression_bomb_read() -> Page:
    return page(
        BOMB + " (async () => { const s = new DecompressionStream('deflate-raw');"
        " const w = s.writable.getWriter(); const r = s.readable.getReader(); let total = 0;"
        " (async () => { for (;;) { const {done, value} = await r.read(); if (done) break;"
        " total += value.byteLength; } })();"
        " await w.write(bomb(8 << 20)); await new Promise((res) => setTimeout(res, 100));"
        " console.warn('bomb read ' + total); })();"
    )


@case(
    "A `CompressionStream` that gets 1 MiB chunks without end while a reader takes the output: "
    "each chunk is compressed and its output queued only as the reader takes it, so the memory "
    "stays small (ADR 0058 section 8)",
    swb_args=real_run(8000),
    time_limit_s=30,
    rss_limit_mib=800,
    expect_log="compressed 64 MiB",
)
def streams_compression_endless_input() -> Page:
    return page(
        "(async () => { const s = new CompressionStream('gzip'); const w = s.writable.getWriter();"
        " const r = s.readable.getReader();"
        " (async () => { for (;;) { const {done} = await r.read(); if (done) break; } })();"
        " const chunk = new Uint8Array(1 << 20); let n = 0;"
        " for (;;) { await w.write(chunk);"
        " if (++n === 64) console.warn('compressed 64 MiB'); } })();"
    )


@case(
    "A `CompressionStream` that nobody reads and a loop that writes 1 MiB chunks without waiting: "
    "the writes queue in the writable stream, which counts in the heap, so an allocation of the "
    "page fails at the heap limit of 512 MiB with a RangeError (ADR 0058 section 2)",
    swb_args=JS,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="Array buffer allocation failed",
)
def streams_compression_unread_writes() -> Page:
    return page(
        "const s = new CompressionStream('deflate'); const w = s.writable.getWriter();"
        " for (;;) w.write(new Uint8Array(1 << 20));"
    )


@case(
    "`console` with 100,000 labels of `time()` and (after the log of the page passed its limit "
    "of 1,000 lines) of `count()`, 100,000 open groups, and `dir`, `table`, `dirxml`, `assert` "
    "and `trace` of a cyclic object, an array of 100,000 numbers, an object of 5,000 "
    "properties and an object nested 200,000 levels: the counters and timers keep 1,000 labels "
    "each, the indentation stops at 20 groups, and the text of a call is bounded (ADR 0028 "
    "feature 4c2)",
    swb_args=LONG,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="console done",
)
def streams_console_state_and_large_values() -> Page:
    return page(
        "const big = Array.from({length: 100000}, (_, i) => i); const wide = {};"
        " for (let i = 0; i < 5000; i++) wide['k' + i] = 'v'.repeat(200);"
        " const cyc = {}; cyc.self = cyc; cyc.list = [cyc, big]; let deep = {};"
        " for (let i = 0; i < 200000; i++) deep = {deep};"
        " for (let i = 0; i < 100000; i++) console.time('t ' + i);"
        " for (let i = 0; i < 100000; i++) console.group();"
        " console.dir(cyc); console.table(big); console.dir(wide); console.dirxml(deep);"
        " console.assert(false, deep, wide); console.trace(cyc);"
        " for (let i = 0; i < 100000; i++) console.groupEnd();"
        " console.warn('console done');"
        " for (let i = 0; i < 100000; i++) console.count('label ' + i);"
    )
