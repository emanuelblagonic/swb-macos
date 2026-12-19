"""The bodies of `fetch()` that arrive in parts (M22 step 6, ADR 0058 section 5), in real time
against the local server of mode `mixed` (`/endless...` sends without end as fast as the client
takes it): an endless body that nobody reads, 100 endless bodies read one chunk at a time while
another `fetch()` must answer, thousands of bodies that nobody reads, an arriving body cloned in a
loop, and `text()` of an endless body. A body in collect mode counts in the document's budget of
256 MiB and fails past it; a body in stream mode holds the sender back at 1 MiB; at most 32
bodies wait for their page on threads of their own, so no number of them holds the 8 places of
the network."""

from swbtools.hostile_cases.core import Page, case, doc

SERVER = "http://127.0.0.1:__PORT__/"


def real_run(settle_ms: int) -> tuple[str, ...]:
    """The swb options of a page with scripts in real time, run for `settle_ms` after its
    load."""
    return ("--js", "--settle-ms", str(settle_ms))


def page(script: str) -> Page:
    return Page(doc(f"<p>fetch bodies</p><script>{script}</script>"))


@case(
    "An endless body that nobody reads: the thread reads it in collect mode until the "
    "document's budget of 256 MiB is full, and the body fails",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(8000),
    server="mixed",
    expect_log="does not fit in the memory budget",
)
def fetch_endless_unread() -> Page:
    return page(f"fetch('{SERVER}endless').then((r) => {{ window.kept = r; }});")


@case(
    "100 endless bodies read one chunk at a time, one read each 100 ms: 32 wait for the page in "
    "stream mode (each holds the sender back at 1 MiB), the others stay in collect mode and fail "
    "at the budget; another `fetch()` gets its answer meanwhile",
    time_limit_s=30,
    rss_limit_mib=1536,
    swb_args=real_run(8000),
    server="mixed",
    expect_log="small answered ok",
)
def fetch_endless_slow_readers() -> Page:
    return page(
        "const readers = []; for (let i = 0; i < 100; i++) fetch("
        f"'{SERVER}endless?' + i).then((r) => readers.push(r.body.getReader()));"
        " setInterval(() => { for (const r of readers) r.read().catch(() => {}); }, 100);"
        f" setTimeout(() => fetch('{SERVER}small').then((r) => r.text()).then((t) =>"
        " console.warn('small answered ' + (t.length > 0 ? 'ok' : 'empty'))), 1000);"
    )


@case(
    "3,000 small bodies that nobody reads, all kept: each is a reader of a body that ended, and "
    "the bytes count in the budget",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(4000),
    server="mixed",
    expect_log="kept 3000",
)
def fetch_many_unread_bodies() -> Page:
    return page(
        "const kept = []; let n = 0; for (let i = 0; i < 3000; i++) fetch("
        f"'{SERVER}small?' + i).then((r) => {{ kept.push(r); if (++n === 3000)"
        " console.warn('kept ' + kept.length); }, () => { if (++n === 3000) console.warn('kept ' +"
        " kept.length); });"
    )


@case(
    "An endless body cloned 10,000 times while it arrives: each clone is a reader with its own "
    "position, the body stays in collect mode, and the parts that the first reader has not read "
    "fill the budget, so the body fails for all clones",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(8000),
    server="mixed",
    expect_log="clones 10000",
)
def fetch_clone_loop_arriving() -> Page:
    return page(
        f"fetch('{SERVER}endless').then((r) => {{ window.all = [r]; for (let i = 0; i < 10000;"
        " i++) all.push(all[all.length - 1].clone()); console.warn('clones ' + (all.length - 1));"
        " all[0].text().catch((e) => console.warn('first ' + e.name)); });"
    )


@case(
    "`text()` of an endless body: the parts wait in the body until its end, so the budget of "
    "256 MiB stops it (not the memory of the machine), and the read rejects with a `TypeError`",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(8000),
    server="mixed",
    expect_log="text TypeError",
)
def fetch_text_of_endless() -> Page:
    return page(
        f"fetch('{SERVER}endless').then((r) => r.text()).then(() => console.warn('text read'),"
        " (e) => console.warn('text ' + e.name));"
    )
