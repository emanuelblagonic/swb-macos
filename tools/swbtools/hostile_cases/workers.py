"""Dedicated workers with their threads, in real time (M22 step 3.3, ADR 0057 sections 8, 9
and 12): the limits of the threads, the queue, the heaps, the messages and the timers of all
workers of a page together. The page goes on in each case: it counts its own timers while the
workers run, and swb ends at the end of the case without waiting for a thread. The cases of
nested workers, `importScripts` and synchronous requests come with step 3.5."""

from swbtools.hostile_cases.core import Page, case, doc


def real_run(settle_ms: int) -> tuple[str, ...]:
    """The swb options of a page with scripts in real time, which runs for `settle_ms` after
    its load."""
    return ("--js", "--settle-ms", str(settle_ms))


SETUP = (
    "const mk = (source) => new Worker(URL.createObjectURL(new Blob([source])));"
    "let ticks = 0; setInterval(() => ticks++, 10);"
    "const report = (ms, what) => setTimeout(() => console.warn('workers done '"
    " + (ticks > 20 ? 'alive ' : 'late ') + what()), ms);"
)


def page(script: str) -> Page:
    return Page(doc(f"<p>workers</p><script>{SETUP}{script}</script>"))


@case(
    "128 workers in an endless loop, the limit of threads (ADR 0057 section 9), and 100 more "
    "that wait: the page's timers go on, `terminate()` of all returns at once, and the process "
    "ends while some of the threads still run",
    time_limit_s=15,
    swb_args=real_run(3000),
    expect_log=("the page has 128 workers, the limit", "workers done alive"),
)
def workers_128_endless() -> Page:
    return page(
        "const all = []; for (let i = 0; i < 228; i++) all.push(mk('for (;;);'));"
        "report(1500, () => { const t = performance.now();"
        " for (const w of all.slice(0, 64)) w.terminate();"
        " return performance.now() - t < 1000; });"
    )


@case(
    "2,000 endless workers made in a loop and never terminated: 128 run, 1,024 wait, and the "
    "others get an `error` event with one warning (ADR 0057 section 9)",
    time_limit_s=15,
    swb_args=real_run(3000),
    expect_log=("1024 workers of the page wait for a thread", "workers done alive 848"),
)
def workers_2000_never_terminated() -> Page:
    return page(
        "let errors = 0; const url = URL.createObjectURL(new Blob(['for (;;);']));"
        "const all = []; for (let i = 0; i < 2000; i++) {"
        " const w = new Worker(url); w.onerror = () => errors++; all.push(w); }"
        "report(1500, () => errors);"
    )


@case(
    "2,000 endless workers, each terminated at once, then 20 that answer: a thread counts until "
    "it has ended, so the loop cannot pile up threads, and the places come back",
    time_limit_s=15,
    swb_args=real_run(3000),
    expect_log="workers done alive 20",
)
def workers_2000_terminated_at_once() -> Page:
    return page(
        "for (let i = 0; i < 2000; i++) mk('for (;;);').terminate();"
        "let up = 0; for (let i = 0; i < 20; i++) mk('postMessage(1)').onmessage = () => up++;"
        "report(1500, () => up);"
    )


@case(
    "A page that posts 200,000 messages to a busy worker, and 8 workers that post without end "
    "to the page: the messages that wait stay within 65,536 for each sender (ADR 0057 section "
    "9), and the page's timers go on. A timer waits for the messages that came before it: it is "
    "1.2 to 1.8 s late here, and 3.3 to 3.9 s in Chromium 148",
    time_limit_s=20,
    rss_limit_mib=1536,
    swb_args=real_run(8000),
    expect_log=("messages (", "workers done"),
)
def workers_message_floods() -> Page:
    return page(
        "const busy = mk('for (;;);'); for (let i = 0; i < 200000; i++) busy.postMessage({i});"
        "let got = 0; const all = [];"
        "for (let i = 0; i < 8; i++) { const w = mk('for (let i = 0; ; i++) postMessage({i});');"
        " w.onmessage = () => got++; all.push(w); }"
        "report(1500, () => { for (const w of all) w.terminate(); return got > 100; });"
    )


@case(
    "128 workers that post messages of 8 MiB at the same time to a busy page: what waits stays "
    "within 256 MiB for all workers of the page together (ADR 0057 section 9)",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=real_run(4000),
    expect_log=("messages (", "workers done"),
)
def workers_large_messages_at_the_same_time() -> Page:
    return page(
        "const url = URL.createObjectURL(new Blob(["
        "'const b = new ArrayBuffer(8 << 20); for (;;) postMessage(b);']));"
        "const all = []; let bytes = 0; for (let i = 0; i < 128; i++) {"
        " const w = new Worker(url); all.push(w);"
        " w.onmessage = (e) => bytes += e.data.byteLength; }"
        "const end = performance.now() + 1000; while (performance.now() < end);"
        "report(1000, () => { for (const w of all) w.terminate(); return bytes > 0; });"
    )


@case(
    "64 workers that fill their heaps at the same time: together they stay near 512 MiB (ADR "
    "0057 section 9, the heap share), each ends alone with an `error` event, and a worker that "
    "starts later works",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=real_run(8000),
    expect_log=("after a task reached a limit", "workers done alive true again"),
)
def workers_fill_their_heaps() -> Page:
    return page(
        "let errors = 0; for (let i = 0; i < 64; i++)"
        " mk('const keep = []; for (;;) keep.push(new Array(1000).fill(1.5));')"
        ".onerror = () => errors++;"
        "let again = ''; setTimeout(() => mk('postMessage(\"again\")').onmessage = (e) =>"
        " again = e.data, 6000);"
        "report(7000, () => (errors > 32) + ' ' + again);"
    )


@case(
    "128 workers of one Blob URL with a script of 60 MiB: the copies of the script that the "
    "workers hold while they load and run it stay within the 512 MiB for all workers of the "
    "page together (ADR 0057 section 9); without that they took 130 MiB for each worker",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=real_run(5000),
    expect_log=("hold too much memory", "workers done alive true"),
)
def workers_large_scripts() -> Page:
    return page(
        "let up = 0, errors = 0;"
        "const url = URL.createObjectURL(new Blob(['postMessage(1);', ' '.repeat(60 << 20)]));"
        "for (let i = 0; i < 128; i++) { const w = new Worker(url);"
        " w.onmessage = () => up++; w.onerror = () => errors++; }"
        "report(4000, () => up > 0 && up + errors === 128);"
    )


@case(
    "16 ports in a circle of 8 workers: each worker sends each port on with the next message, "
    "while the page makes and drops channels (the sweep of the hub, ADR 0057 section 5)",
    time_limit_s=15,
    swb_args=real_run(3000),
    expect_log="workers done alive true",
)
def workers_ports_in_a_circle() -> Page:
    return page(
        "const source = 'let out; onmessage = (e) => { if (e.data === 0) { out = e.ports[0];"
        " e.ports[1].onmessage = pass; } else pass(e); }; let n = 0;"
        " const pass = (e) => { if (++n % 1000 === 0) postMessage(n);"
        " out.postMessage(1, e.ports); };';"
        "const all = Array.from({length: 8}, () => mk(source)); let seen = 0;"
        "for (const w of all) w.onmessage = () => seen++;"
        "const roads = all.map(() => new MessageChannel());"
        "all.forEach((w, i) => w.postMessage(0, [roads[i].port1, roads[(i + 7) % 8].port2]));"
        "for (let i = 0; i < 16; i++) all[i % 8].postMessage(1, [new MessageChannel().port1]);"
        "setInterval(() => { for (let i = 0; i < 200; i++) { const c = new MessageChannel();"
        " c.port1.postMessage(0, [new MessageChannel().port1]); c.port1.close(); } }, 5);"
        "report(1500, () => seen > 0);"
    )


@case(
    "16 workers that set timers in a loop, some with 1 MiB of code each: the timers of all "
    "workers of a page stay within the limits of one document (ADR 0057 section 9)",
    time_limit_s=20,
    swb_args=real_run(3000),
    expect_log=("the timers of the document reached the limit", "workers done alive"),
)
def workers_timer_floods() -> Page:
    return page(
        "for (let i = 0; i < 16; i++) mk(i % 2 ? 'for (;;) setTimeout(() => {}, 1e8);'"
        " : 'for (;;) setTimeout(\" \".repeat(1 << 20), 1e8);');"
        "report(2000, () => 'timers');"
    )


@case(
    "Workers that do not want to end: `try` and `finally` with endless loops, endless "
    "microtasks, `error` listeners and getters of thrown objects that loop. `terminate()` ends "
    "each, so that 600 of them in turn never need more than the 128 threads",
    time_limit_s=20,
    swb_args=real_run(6000),
    expect_log="workers done alive 600",
    forbid_log="the page has 128 workers, the limit",
)
def workers_that_resist_terminate() -> Page:
    return page(
        "const sources = ['for (;;) { try { for (;;); } catch {} finally { for (;;); } }',"
        "'const f = () => Promise.resolve().then(f); f();',"
        "'onerror = () => { for (;;); }; throw 1;',"
        "'const o = { get message() { for (;;); } }; for (;;) reportError(o);',"
        "'onunhandledrejection = () => { for (;;); }; Promise.reject(1);',"
        "'const f = () => { setTimeout(f); setTimeout(f); }; f();'];"
        "let made = 0; const step = () => { const all = sources.map(mk);"
        " setTimeout(() => { for (const w of all) w.terminate(); made += all.length;"
        " if (made < 600) step(); }, 20); }; step();"
        "report(5000, () => made);"
    )
