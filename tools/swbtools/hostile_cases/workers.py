"""Dedicated workers with their threads (ADR 0057 sections 8 to 10 and 12): the limits of the
threads, the queue, the heaps, the messages and the timers of all workers of a page together.
The first cases run in real time (M22 step 3.3), then those of the network in workers (step
3.5), and those at the end in virtual time (step 3.4).
The page goes on in each case: it counts its own timers while the workers run, and swb ends at
the end of the case without waiting for a thread. The cases of module workers, `import()` and
nested workers (step 3.6) are at the end of the file."""

import json

from swbtools.hostile_cases.core import REPLAY, REPLAY_URL, Page, case, doc
from swbtools.hostile_cases.modules import replay_scripts_page


def real_run(settle_ms: int) -> tuple[str, ...]:
    """The swb options of a page with scripts in real time, which runs for `settle_ms` after
    its load."""
    return ("--js", "--settle-ms", str(settle_ms))


def virtual_run(settle_ms: int) -> tuple[str, ...]:
    """The swb options of a page with scripts in virtual time, which runs for `settle_ms` of
    page time after its load."""
    return ("--js", "--virtual-time", "--settle-ms", str(settle_ms))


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


# The network in workers. The server `mixed` never answers `/never...`.

SERVER = "http://127.0.0.1:__PORT__/"
SYNC = (
    "const sync = (url) => { const x = new XMLHttpRequest(); x.open('GET', url, false); x.send();"
    " return x.responseText.length; };"
)


@case(
    "A frame whose 40 workers wait in `importScripts()` and in synchronous requests for a server "
    "that never answers goes away: the threads end at once, the places at the network are free "
    "again, and new workers get their answers. Then 40 more wait while the process ends",
    time_limit_s=15,
    swb_args=real_run(3500),
    server="mixed",
    expect_log="workers done alive 20",
)
def workers_blocked_when_the_page_goes() -> Page:
    blocked = (
        "const block = (n) => { for (let i = 0; i < n; i++)"
        f" mk(i % 2 ? `importScripts('{SERVER}never' + ${{i}})`"
        f" : `{SYNC} sync('{SERVER}never' + ${{i}})`); }};"
    )
    frame = f"<script>{SETUP}{blocked}block(40);</script>".replace('"', "&quot;")
    return Page(
        doc(
            f'<iframe id=f srcdoc="{frame}"></iframe><script>{SETUP}{blocked}'
            "let up = 0; setTimeout(() => { document.getElementById('f').remove();"
            " for (let i = 0; i < 20; i++)"
            f" mk(`importScripts('{SERVER}a'); fetch('{SERVER}b').then(() => postMessage(1))`)"
            ".onmessage = () => up++; }, 1000);"
            "report(2500, () => { block(40); return up; });</script>"
        )
    )


@case(
    "128 workers, the limit, in synchronous requests to a server that never answers: at most 4 "
    "of the 8 places for such requests are theirs, so the page's own 50 `fetch()` calls get their "
    "answers (ADR 0057 section 5)",
    time_limit_s=15,
    swb_args=real_run(3000),
    server="mixed",
    expect_log="workers done alive 50",
)
def workers_128_synchronous_requests() -> Page:
    return page(
        "for (let i = 0; i < 128; i++)"
        f" mk(`{SYNC} for (;;) {{ try {{ sync('{SERVER}never' + ${{i}}); }} catch {{}} }}`);"
        "let ok = 0; setTimeout(() => { for (let i = 0; i < 50; i++)"
        f" fetch('{SERVER}x' + i).then(() => ok++); }}, 1000);"
        "report(2500, () => ok);"
    )


@case(
    "One worker with 100,000 `fetch()` calls: 16,384 wait and the others fail with one warning. 20 "
    "workers that come later get their scripts and their answers before it, because the workers "
    "take turns for the places",
    time_limit_s=20,
    swb_args=real_run(4000),
    server="mixed",
    expect_log=("too many fetch() requests wait", "workers done alive 20"),
)
def workers_one_with_100000_fetches() -> Page:
    return page(
        f"mk(`for (let i = 0; i < 100000; i++) fetch('{SERVER}m' + i).catch(() => {{}});`);"
        "let up = 0; setTimeout(() => { for (let i = 0; i < 20; i++)"
        f" mk(`importScripts('{SERVER}a'); fetch('{SERVER}b').then(() => postMessage(1))`)"
        ".onmessage = () => up++; }, 1000);"
        "report(3000, () => up);"
    )


@case(
    "8 workers whose script imports itself without end, with and without a `catch` at each level: "
    "the recursion ends with a `RangeError`, as any other",
    time_limit_s=20,
    swb_args=real_run(3000),
    expect_log="workers done alive 8",
)
def workers_import_themselves() -> Page:
    return page(
        "let up = 0; for (let i = 0; i < 8; i++)"
        " mk(`let n = 0; const u = URL.createObjectURL(new Blob(["
        "${i % 2 ? \"'n++; importScripts(u)'\""
        " : \"'n++; try { importScripts(u) } catch { n++ }'\"}]));"
        " try { importScripts(u); } catch {} postMessage(n);`)"
        ".onmessage = (e) => up += e.data > 10;"
        "report(2500, () => up);"
    )


@case(
    "Answers of 300 MiB for 9 workers at the same time, in `fetch()`, `importScripts()` and "
    "synchronous requests: each fails at the budget of 256 MiB for all workers of the page, or at "
    "the share of the heaps, and the workers go on",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=real_run(12000),
    server="mixed",
    expect_log=("bytes", "workers done alive 9"),
)
def workers_huge_answers() -> Page:
    return page(
        "let up = 0; const calls = ["
        f"`fetch('{SERVER}huge').then((r) => r.text())`,"
        f"`Promise.resolve().then(() => importScripts('{SERVER}huge'))`,"
        f"`Promise.resolve().then(() => sync('{SERVER}huge'))`];"
        "for (let i = 0; i < 9; i++)"
        f" mk(`{SYNC} ${{calls[i % 3]}}.catch(() => postMessage(sync('{SERVER}a')))`)"
        ".onmessage = () => up++;"
        "report(11000, () => up);"
    )


# In virtual time the page and its workers take turns (ADR 0057 section 10): the page waits for
# each worker before it moves its clock. `ticks` counts timers of 10 ms, so `alive` needs more
# than 200 ms of page time; the cases with endless workers print `late`.


@case(
    "Virtual time: 128 endless workers and 100 that wait for a thread. The clock moves by the 10 "
    "ms that the run asks for, and `terminate()` of some lets others start",
    time_limit_s=40,
    swb_args=virtual_run(10),
    expect_log=("the page has 128 workers, the limit", "workers done late 64"),
)
def workers_virtual_128_endless() -> Page:
    return page(
        "const all = []; let up = 0; for (let i = 0; i < 228; i++) {"
        " const w = mk(i < 128 ? 'for (;;);' : 'postMessage(1); for (;;);');"
        " w.onmessage = () => up++; all.push(w); }"
        "setTimeout(() => { for (const w of all.slice(0, 64)) w.terminate(); }, 3);"
        "report(8, () => up);"
    )


@case(
    "Virtual time: an endless worker and one that posts in an endless loop: the page's clock "
    "moves by the 20 ms that the run asks for, and the page gets messages. (The time limit of a "
    "run beside an endless worker: `the_timeout_of_a_run_holds` in `tests/workers/turns.rs`)",
    time_limit_s=40,
    swb_args=virtual_run(20),
    expect_log="workers seen true",
)
def workers_virtual_endless_posts() -> Page:
    return page(
        "let got = 0; mk('for (;;);');"
        "mk('for (;;) postMessage(1);').onmessage = () => {"
        " if (++got === 1000) console.warn('workers seen true'); };"
    )


@case(
    "Virtual time: 2,000 endless workers, each terminated at once, then 20 that answer: the "
    "threads end in their turns, and the places come back",
    time_limit_s=20,
    swb_args=virtual_run(300),
    expect_log="workers done alive 20",
)
def workers_virtual_2000_terminated_at_once() -> Page:
    return page(
        "for (let i = 0; i < 2000; i++) mk('for (;;);').terminate();"
        "let up = 0; for (let i = 0; i < 20; i++) mk('postMessage(1)').onmessage = () => up++;"
        "report(250, () => up);"
    )


@case(
    "Virtual time: 200,000 messages to a busy worker, and 4 workers that post 100,000 messages "
    "each: each post ends a turn, the messages that wait stay within 65,536 for each sender, and "
    "the page gets through them (0.01 ms of page time for each task)",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=virtual_run(6000),
    expect_log=("messages (", "workers done alive true"),
)
def workers_virtual_message_floods() -> Page:
    return page(
        "const busy = mk('for (let i = 0; i < 1e6; i++); onmessage = () => {};');"
        "for (let i = 0; i < 200000; i++) busy.postMessage({i});"
        "let got = 0; for (let i = 0; i < 4; i++)"
        " mk('for (let i = 0; i < 100000; i++) postMessage({i});').onmessage = () => got++;"
        "report(5000, () => got > 100000);"
    )


@case(
    "Virtual time: the workers that resist `terminate()`, 120 in turn, and 4 that fill their heaps",
    time_limit_s=40,
    swb_args=virtual_run(400),
    expect_log=("after a task reached a limit", "workers done alive 120 4"),
)
def workers_virtual_that_resist_terminate() -> Page:
    return page(
        "const sources = ['for (;;) { try { for (;;); } catch {} finally { for (;;); } }',"
        "'const f = () => Promise.resolve().then(f); f();',"
        "'onerror = () => { for (;;); }; throw 1;',"
        "'const o = { get message() { for (;;); } }; for (;;) reportError(o);',"
        "'onunhandledrejection = () => { for (;;); }; Promise.reject(1);',"
        "'const f = () => { setTimeout(f); setTimeout(f); }; f();'];"
        "let made = 0, full = 0; const step = () => { const all = sources.map(mk);"
        " setTimeout(() => { for (const w of all) w.terminate(); made += all.length;"
        " if (made < 120) step(); }, 2); }; step();"
        "for (let i = 0; i < 4; i++)"
        " mk('const keep = []; for (;;) keep.push(new Array(1000).fill(1.5));')"
        ".onerror = () => full++;"
        "report(350, () => made + ' ' + full);"
    )


@case(
    "Virtual time: 4 workers with 5,000 `fetch()` calls each and 20 with scripts that import "
    "another one: the answers of all come together, and the clock does not run away",
    time_limit_s=40,
    swb_args=virtual_run(300),
    server="mixed",
    expect_log="workers done alive 24",
)
def workers_virtual_many_fetches() -> Page:
    return page(
        "let up = 0; for (let i = 0; i < 24; i++) mk(i < 4"
        f" ? `let n = 0; for (let i = 0; i < 5000; i++) fetch('{SERVER}m' + i)"
        ".finally(() => { if (++n === 5000) postMessage(1); }).catch(() => {});`"
        f" : `importScripts('{SERVER}a', '{SERVER}b');"
        f" fetch('{SERVER}c').then(() => postMessage(1));`"
        ").onmessage = () => up++;"
        "report(250, () => up);"
    )


@case(
    "Virtual time: 2,000 nested `new Worker` calls in each of 8 workers, and 40 workers with a "
    "syntax error: the errors come, and nothing waits",
    time_limit_s=20,
    swb_args=virtual_run(300),
    expect_log="workers done alive 8 40",
)
def workers_virtual_nested_and_errors() -> Page:
    return page(
        "let up = 0, errors = 0; for (let i = 0; i < 8; i++)"
        " mk('const url = URL.createObjectURL(new Blob([]));"
        " for (let i = 0; i < 2000; i++) new Worker(url).postMessage(i); postMessage(1);')"
        ".onmessage = () => up++;"
        "for (let i = 0; i < 40; i++)"
        " new Worker('data:text/javascript,(').onerror = (e) => { errors++; e.preventDefault(); };"
        "report(250, () => up + ' ' + errors);"
    )


# ----- Module workers, import() and nested workers (M22 step 3.6) -----

REPLAYED = "new Worker('w.js', {type: 'module'})"


def module_page(script: str, files: dict[str, str]) -> Page:
    """A replayed page (`http://hostile.test/`) with `files` and a script after `SETUP`."""
    return replay_scripts_page(doc(f"<p>workers</p><script>{SETUP}{script}</script>"), files)


@case(
    "A module worker whose graph is a chain of 10,000 modules, each importing the next, from a "
    "replayed site: the graph loads one fetch after the other and the worker runs it",
    time_limit_s=40,
    swb_args=(*REPLAY, "--settle-ms", "20000"),
    url=REPLAY_URL,
    expect_log="chain ran 10000",
)
def workers_module_chain_10000() -> Page:
    n = 10_000
    files = {
        f"m{i}.js": f"import './m{i + 1}.js'; self.c = (self.c || 0) + 1;" for i in range(n - 1)
    }
    files[f"m{n - 1}.js"] = "self.c = (self.c || 0) + 1;"
    files["w.js"] = "import './m0.js'; postMessage(self.c);"
    return module_page(f"{REPLAYED}.onmessage = (e) => console.warn('chain ran ' + e.data);", files)


@case(
    "A module worker whose root imports 10,000 modules at once, from a replayed site: the "
    "requests wait for the places that the workers share, and the graph links and runs",
    time_limit_s=40,
    swb_args=(*REPLAY, "--settle-ms", "20000"),
    url=REPLAY_URL,
    expect_log="fan ran 10000",
)
def workers_module_fan_out_10000() -> Page:
    n = 10_000
    files = {f"m{i}.js": "self.c = (self.c || 0) + 1;" for i in range(n)}
    files["w.js"] = "".join(f"import './m{i}.js';" for i in range(n)) + "postMessage(self.c);"
    return module_page(f"{REPLAYED}.onmessage = (e) => console.warn('fan ran ' + e.data);", files)


@case(
    "8 module workers that import themselves, with `import()` of themselves in a function and "
    "a top-level `await` of such an `import()` that never settles: nothing recurses or waits "
    "for ever, and the page's timers go on",
    time_limit_s=20,
    swb_args=(*REPLAY, "--settle-ms", "3000"),
    url=REPLAY_URL,
    expect_log="workers done alive 8",
)
def workers_module_imports_itself() -> Page:
    files = {
        "w.js": "import './w.js'; import * as me from './w.js'; export const x = 1;"
        "const again = () => import('./w.js'); again().then(() => postMessage(1));"
        "if (name === 'stuck') await import(import.meta.url);",
        "stuck.js": "await import(import.meta.url);",
    }
    return module_page(
        "let up = 0; for (let i = 0; i < 8; i++) {"
        f" const w = {REPLAYED}; w.onmessage = () => up++; }}"
        "new Worker('stuck.js', {type: 'module'});"
        "report(2500, () => up);",
        files,
    )


@case(
    "A module worker and a classic worker whose scripts are 300 redirects long, and 40 whose "
    "modules redirect without end: each gets an `error` event, and the redirect limit holds",
    time_limit_s=30,
    swb_args=(*REPLAY, "--settle-ms", "3000"),
    url=REPLAY_URL,
    expect_log="redirects 82",
)
def workers_redirect_chains() -> Page:
    html = doc(
        f"<p>workers</p><script>{SETUP}let errors = 0;"
        "const fail = (w) => { w.onerror = (e) => { errors++; e.preventDefault(); }; };"
        "fail(new Worker('r0.js')); fail(new Worker('r0.js', {type: 'module'}));"
        "for (let i = 0; i < 40; i++) { fail(new Worker('loop.js?' + i));"
        " fail(new Worker('loop.js?' + i, {type: 'module'})); }"
        "setTimeout(() => console.warn('redirects ' + errors), 2500);</script>"
    )
    entries = [
        {
            "method": "GET",
            "url": REPLAY_URL,
            "status": 200,
            "headers": [["content-type", "text/html; charset=utf-8"]],
            "body": "files/index.html",
        },
        {
            "method": "GET",
            "url": "http://hostile.test/loop.js",
            "status": 302,
            "headers": [["location", "loop.js"]],
            "body": "files/empty",
        },
    ]
    for i in range(300):
        entries.append(
            {
                "method": "GET",
                "url": f"http://hostile.test/r{i}.js",
                "status": 302,
                "headers": [["location", f"r{i + 1}.js"]],
                "body": "files/empty",
            }
        )
    files: dict[str, str | bytes] = {"files/index.html": html, "files/empty": ""}
    files["manifest.json"] = json.dumps({"version": 1, "entries": entries})
    return Page(html, files)


TREE = (
    "const d = Number(name); onmessage = () => {};"
    " if (d < 12) for (let i = 0; i < 3; i++)"
    " new Worker(location.href, {name: String(d + 1)}).onmessage = () => {};"
)
FLOOD = (
    "onmessage = () => {}; for (let i = 0; i < 3000; i++)"
    " new Worker(location.href, {name: 'x'}).onerror = () => {};"
)


def start_and_end(source: str) -> Page:
    """A worker of `source`, which `terminate()` ends after 1.5 s."""
    return page(
        f"const t = new Worker(URL.createObjectURL(new Blob([{json.dumps(source)}])),"
        " {name: '1'}); setTimeout(() => t.terminate(), 1500);"
        "report(2500, () => 'tree');"
    )


@case(
    "A tree of workers, each making 3 children down to 12 levels: the limits of the depth (16), "
    "the threads (128) and the queue (1,024) hold, the page's timers go on, and `terminate()` "
    "of the root frees all",
    time_limit_s=20,
    swb_args=real_run(3500),
    expect_log=("the page has 128 workers, the limit", "workers done alive"),
)
def workers_tree_past_the_limits() -> Page:
    return start_and_end(TREE)


@case(
    "A worker that makes 3,000 workers of its own script, each of which does the same: the "
    "threads (128) and the queue (1,024) hold, the others get an `error` event, and the page's "
    "limit of 32,768 `Worker` objects bounds their memory",
    time_limit_s=20,
    swb_args=real_run(3500),
    expect_log=("the page has 128 workers, the limit", "workers done alive"),
)
def workers_start_themselves_without_end() -> Page:
    return start_and_end(FLOOD)
