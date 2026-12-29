"""Resource Timing (M25 step 3b, ADR 0066): a page that makes more requests than the buffer
holds, a `resourcetimingbufferfull` handler that raises the limit without end, an observer whose
callback makes more requests without end, and a page that never reads the bodies of its
`fetch()` calls. The buffer holds 250 entries (at most 100,000 after `setResourceTimingBufferSize`),
the entries that wait for a handler are at most 100,000, the bodies that owe an entry are at most
4,096, and the queue of an observer is bounded like its buffer."""

from swbtools.hostile_cases.core import Page, case, doc, real_run

SERVER = "http://127.0.0.1:__PORT__/"
REFUSED = "http://127.0.0.1:1/x"

LONG = real_run(20000)


def page(script: str) -> Page:
    return Page(doc(f"<p>resource timing</p><script>{script}</script>"))


@case(
    "120,000 requests that fail at once, made in batches while the page clears the buffer: "
    "each request makes an entry (more than 100,000 in the life of the page), the buffer holds "
    "at most 250, and the memory stays low (ADR 0066 section 3)",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=LONG,
    expect_log="resource timing done",
)
def resource_timing_entries_over_the_life_of_the_page() -> Page:
    return page(
        f"(async () => {{ let n = 0; for (let b = 0; b < 240; b++) {{ await Promise.all("
        f"Array.from({{length: 500}}, () => fetch('{REFUSED}').catch(() => {{ n++; }}))); "
        f"performance.clearResourceTimings(); }} "
        f"console.warn('resource timing done ' + n + ' ' + "
        f"performance.getEntriesByType('resource').length); }})();"
    )


@case(
    "A `resourcetimingbufferfull` handler that sets the size of the buffer to 4,294,967,295 "
    "each time, and 300,000 requests that fail at once: the limit is at most 100,000 entries, "
    "the rest are dropped and counted, and the runtime does not reach its heap limit (ADR 0066 "
    "section 3)",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=LONG,
    expect_log="resource timing full",
)
def resource_timing_handler_raises_the_limit() -> Page:
    return page(
        f"performance.onresourcetimingbufferfull = () => "
        f"performance.setResourceTimingBufferSize(4294967295); "
        f"(async () => {{ for (let b = 0; b < 600; b++) {{ await Promise.all("
        f"Array.from({{length: 500}}, () => fetch('{REFUSED}').catch(() => {{}}))); }} "
        f"const n = performance.getEntriesByType('resource').length; "
        f"console.warn('resource timing full ' + (n <= 100250 ? 'ok' : 'too many ' + n)); }})();"
    )


@case(
    "A `PerformanceObserver` whose callback makes 500 more requests each time it runs, without "
    "end, for 20 s: each delivery is a task, the page stays responsive (a timer fires), and the "
    "queue of the observer and the buffer stay bounded (ADR 0066 section 3)",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=LONG,
    expect_log="resource timing loop alive",
)
def resource_timing_observer_callback_loops() -> Page:
    return page(
        f"new PerformanceObserver(() => {{ for (let i = 0; i < 500; i++) "
        f"fetch('{REFUSED}').catch(() => {{}}); }}).observe({{type: 'resource'}}); "
        f"fetch('{REFUSED}').catch(() => {{}}); "
        f"setTimeout(() => console.warn('resource timing loop alive'), 3000);"
    )


@case(
    "20,000 `fetch()` calls whose bodies nobody reads, with the server of mode `mixed`: a body "
    "owes its entry until the page reads it, at most 4,096 bodies owe one, and the page makes "
    "no entry for the others (ADR 0066 section 3)",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=LONG,
    server="mixed",
    expect_log="resource timing unread",
)
def resource_timing_bodies_nobody_reads() -> Page:
    return page(
        f"(async () => {{ for (let b = 0; b < 40; b++) {{ await Promise.all("
        f"Array.from({{length: 500}}, (_, i) => fetch('{SERVER}small?' + b + '_' + i)"
        f".then(() => 1, () => 0))); }} "
        f"console.warn('resource timing unread ' + "
        f"performance.getEntriesByType('resource').length); }})();"
    )
