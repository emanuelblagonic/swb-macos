"""`crypto.subtle` (M22 step 4, ADR 0059): the largest buffers in a loop, 100,000 calls whose
promises the page keeps, `importKey` in a loop, calls that never yield, and workers that hash
without end or that `terminate()` stops in the middle of a big digest. The work of a call runs at
the call, in slices of 4 MiB with a check of the time limit and of `terminate()` after each; the
output is made in place. The limit of a page's buffers is its heap, 512 MiB."""

from swbtools.hostile_cases.core import Page, case, doc

REAL = ("--js", "--settle-ms", "500")
LONG = ("--js", "--settle-ms", "3000")

SETUP = (
    "const s = crypto.subtle; const zero = (n) => new Uint8Array(n);"
    "const aes = (mode, n, usages) => s.importKey('raw', zero(n), mode, false, usages);"
    "const hmac = () => s.importKey('raw', zero(32), {name: 'HMAC', hash: 'SHA-256'},"
    " false, ['sign']);"
    "const gcm = (iv, extra = {}) => ({name: 'AES-GCM', iv, ...extra});"
)


def page(script: str) -> Page:
    return Page(doc(f"<p>crypto</p><script>{SETUP}{script}</script>"))


@case(
    "Digests and encryptions of the largest buffers that a page of 512 MiB of heap can hold, in a "
    "loop (128 MiB with SHA-256 and SHA-512, 64 MiB with AES-CBC, AES-CTR and AES-GCM, six "
    "times): each call takes 0.1 to 0.5 s at the call, the memory is the copy of the input and "
    "the output, and the page reaches the end",
    swb_args=("--js", "--settle-ms", "10000"),
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="crypto big done 6",
)
def crypto_subtle_largest_buffers_in_a_loop() -> Page:
    return page(
        "(async () => { const big = zero(128 << 20), half = zero(64 << 20); let n = 0;"
        " const cbc = await s.importKey('raw', zero(16), 'AES-CBC', false, ['encrypt']);"
        " const ctr = await s.importKey('raw', zero(32), 'AES-CTR', false, ['encrypt']);"
        " const gkey = await s.importKey('raw', zero(16), 'AES-GCM', false, ['encrypt']);"
        " for (let i = 0; i < 6; i++) {"
        " await s.digest('SHA-256', big); await s.digest('SHA-512', big);"
        " await s.encrypt({name: 'AES-CBC', iv: zero(16)}, cbc, half);"
        " await s.encrypt({name: 'AES-CTR', counter: zero(16), length: 64}, ctr, half);"
        " await s.encrypt({name: 'AES-GCM', iv: zero(12)}, gkey, half); n++; }"
        " console.warn('crypto big done ' + n); })().catch((e) => console.warn('crypto big ' + e));"
    )


@case(
    "A buffer that is too big for an encryption (400 MiB, the output does not fit the heap of "
    "512 MiB) in a loop of 20 calls: each call rejects with a RangeError before the work, and the "
    "memory does not grow",
    swb_args=REAL,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="crypto too big 20",
)
def crypto_subtle_encrypt_too_big_for_the_heap() -> Page:
    return page(
        "(async () => { const big = zero(400 << 20); let n = 0;"
        " const k = await aes('AES-GCM', 16, ['encrypt']);"
        " for (let i = 0; i < 20; i++) {"
        " try { await s.encrypt(gcm(zero(12)), k, big); }"
        " catch (e) { if (e instanceof RangeError) n++; } }"
        " console.warn('crypto too big ' + n); })();"
    )


@case(
    "100,000 digest calls whose promises the page keeps until the end (the results are 100,000 "
    "ArrayBuffers of 32 bytes): the calls take a second or two, and the promises all resolve",
    swb_args=REAL,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="crypto kept 100000",
)
def crypto_subtle_100000_digests_kept() -> Page:
    return page(
        "(async () => { const kept = []; const data = new TextEncoder().encode('x');"
        " for (let i = 0; i < 100000; i++) kept.push(s.digest('SHA-256', data));"
        " const all = await Promise.all(kept);"
        " console.warn('crypto kept ' + all.filter((r) => r.byteLength === 32).length); })();"
    )


@case(
    "100,000 importKey calls in a loop, each key dropped at once, and 100,000 sign calls of one "
    "key whose promises are not kept: the keys are collected, and the memory stays flat",
    swb_args=REAL,
    time_limit_s=30,
    rss_limit_mib=1024,
    expect_log="crypto keys 100000 100000",
)
def crypto_subtle_import_key_in_a_loop() -> Page:
    return page(
        "(async () => { let n = 0, m = 0;"
        " for (let i = 0; i < 100000; i++) {"
        " const k = await hmac(); n++;"
        " if (i === 0) globalThis.first = k; }"
        " const k = await hmac();"
        " for (let i = 0; i < 100000; i++) { s.sign('HMAC', k, zero(8)); m++; }"
        " await s.sign('HMAC', k, zero(8));"
        " console.warn('crypto keys ' + n + ' ' + m); })();"
    )


@case(
    "A loop that calls digest without awaiting and without end: the work is at the call, so the "
    "script never yields, and the task ends at its time limit of 5 s; the page then goes on",
    swb_args=LONG,
    time_limit_s=20,
    rss_limit_mib=1024,
)
def crypto_subtle_endless_calls_that_never_yield() -> Page:
    return page("const big = zero(64 << 20); for (;;) s.digest('SHA-256', big);")


@case(
    "A worker that hashes without end with `await crypto.subtle.digest` (the loop of the "
    "challenge of git.kernel.org), on a page that counts its own timers: the page's timers go on, "
    "and `terminate()` returns at once",
    swb_args=("--js", "--settle-ms", "2500"),
    time_limit_s=20,
    rss_limit_mib=1024,
    expect_log="crypto worker alive",
)
def crypto_subtle_worker_hashes_without_end() -> Page:
    return page(
        "let ticks = 0; setInterval(() => ticks++, 10);"
        "const source = 'let n = 0; const enc = new TextEncoder();"
        ' for (;;) { await crypto.subtle.digest("SHA-256", enc.encode("x" + n++)); }\';'
        "const w = new Worker(URL.createObjectURL(new Blob([source])), {type: 'module'});"
        "w.onmessage = () => {};"
        "setTimeout(() => { const t = performance.now(); w.terminate();"
        " const ok = ticks > 20 && performance.now() - t < 1000;"
        " console.warn('crypto worker ' + (ok ? 'alive' : 'late')); }, 1500);"
    )


@case(
    "A worker in the middle of a digest of 256 MiB in a loop is stopped by `terminate()`: the call "
    "checks the stop flag after each slice of 4 MiB, so the thread ends within a second",
    swb_args=("--js", "--settle-ms", "3000"),
    time_limit_s=20,
    rss_limit_mib=2048,
    expect_log="crypto terminate ok",
)
def crypto_subtle_terminate_a_worker_in_a_big_digest() -> Page:
    return page(
        "const source = 'const big = new Uint8Array(256 << 20); postMessage(1);"
        ' for (;;) crypto.subtle.digest("SHA-512", big);\';'
        "const w = new Worker(URL.createObjectURL(new Blob([source])));"
        "w.onmessage = () => setTimeout(() => { const t = performance.now(); w.terminate();"
        " const ok = performance.now() - t < 500;"
        " console.warn('crypto terminate ' + (ok ? 'ok' : 'late')); }, 200);"
    )


@case(
    "AES-GCM with an IV of 100 MiB and associated data of 100 MiB, and 10,000 calls with IV "
    "lengths of 1 to 70 bytes and tag lengths in turn: all end, with errors where the tag "
    "length is wrong",
    swb_args=REAL,
    time_limit_s=30,
    rss_limit_mib=2048,
    expect_log="crypto params ok",
)
def crypto_subtle_large_parameters() -> Page:
    return page(
        "(async () => { const k = await aes('AES-GCM', 16, ['encrypt', 'decrypt']);"
        " const big = {additionalData: zero(100 << 20)};"
        " const c = await s.encrypt(gcm(zero(100 << 20), big), k, zero(5));"
        " let bad = 0; const tags = [32, 64, 96, 104, 112, 120, 128, 129, 0, 5];"
        " for (let i = 0; i < 10000; i++) { try {"
        " const params = gcm(zero(1 + (i % 70)), {tagLength: tags[i % tags.length]});"
        " await s.encrypt(params, k, zero(i % 50)); } catch (e) { bad++; } }"
        " const ok = c.byteLength === 21 && bad === 3000;"
        " console.warn('crypto params ' + (ok ? 'ok' : 'wrong ' + c.byteLength + ' ' + bad)); })();"
    )
