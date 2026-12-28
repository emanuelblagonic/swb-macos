"""`EventSource` and `BroadcastChannel` in a hostile page and against a hostile server (M27 step 3,
ADR 0072 sections 8 and 9), in real time against the local server of mode `event_streams`
(`serve_event_stream`; the path decides):

- 1,000 `new EventSource()` in a loop (at most 256 objects of a runtime are open, and 32 streams
  of a page), the rest fail at once;
- a stream that ends at once with `retry: 100`: a request every 100 ms and not faster;
- short events after one long `id` (1 MiB, 64 MiB of events): the events share the id, and the
  page's memory stays small;
- a stream of one endless line: the object ends at 64 MiB;
- 100,000 `new BroadcastChannel()` in a loop (the places of the budget of message ports run out);
- a storm of messages between a document and 8 workers on one channel.

Limits: ADR 0072 sections 8 and 9. The page finds the port in the text `__PORT__`.
"""

import json
import socketserver
import time

from swbtools.hostile_cases.core import Page, case, doc, real_run

SERVER = "http://127.0.0.1:__PORT__/"

HOLD_S = 20.0
"""How long the server sends or holds a connection (the cases end earlier)."""


def serve_event_stream(handler: socketserver.StreamRequestHandler, request: list[str]) -> None:
    """The answers of the mode `event_streams`: `/hold` sends a comment and stays silent for
    `HOLD_S`; `/ends` sends `retry: 100` and one event, and closes; `/long-id` sends an `id` of
    1 MiB and then events of one empty `data` line each, as fast as the client takes them, for
    `HOLD_S`; `/endless-line` sends `data: ` and then `x` without a line end, for `HOLD_S`. Every
    answer allows any origin (the page has none)."""
    path = request[0].split(" ")[1] if request else ""
    head = (
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n"
        "Access-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n"
    )
    handler.wfile.write(head.encode("latin-1"))
    if path.startswith("/hold"):
        handler.wfile.write(b": hold\n\n")
        handler.wfile.flush()
        time.sleep(HOLD_S)
        return
    if path.startswith("/ends"):
        handler.wfile.write(b"retry: 100\ndata: x\n\n")
        return
    deadline = time.monotonic() + HOLD_S
    if path.startswith("/long-id"):
        handler.wfile.write(b"id: " + b"i" * (1 << 20) + b"\n")
        chunk = b"data\n\n" * 10_000
    else:
        handler.wfile.write(b"data: ")
        chunk = b"x" * (64 << 10)
    while time.monotonic() < deadline:
        handler.wfile.write(chunk)


def page(script: str) -> Page:
    return Page(doc(f"<p>event streams</p><script>{script}</script>"))


@case(
    "1,000 `new EventSource()` in a loop against a server that holds the streams: a runtime has "
    "at most 256 open objects and a page 32 streams; the rest fail or wait, and the warnings "
    "stay few; the page goes on",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(3000),
    server="event_streams",
    expect_log=("EventSource objects are open", "constructed 1000"),
)
def event_streams_thousand_constructors() -> Page:
    return page(
        "const all = [];"
        f"for (let i = 0; i < 1000; i++) all.push(new EventSource('{SERVER}hold'));"
        " console.warn('constructed ' + all.length);"
    )


@case(
    "A stream that ends at once and says `retry: 100`: the object connects again every 100 ms "
    "and not faster (at most about 60 requests in 4 s), and the page's timers go on",
    time_limit_s=20,
    rss_limit_mib=1024,
    swb_args=real_run(4000),
    server="event_streams",
    expect_log="reconnects ok",
)
def event_streams_reconnect_storm() -> Page:
    return page(
        "let opens = 0, ticks = 0;"
        f"const es = new EventSource('{SERVER}ends'); es.onopen = () => opens++;"
        " setInterval(() => ticks++, 50);"
        " setTimeout(() => console.warn('reconnects ' + (opens >= 5 && opens <= 60 ? 'ok' :"
        " 'wrong ' + opens) + ', ticks ' + (ticks > 20)), 3500);"
    )


@case(
    "One `id` of 1 MiB, then short events (`data` and a blank line) as fast as the page takes "
    "them: the events share the id (the fork's review found gigabytes here), so the memory stays "
    "below the limit and the page keeps its turns for other tasks",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(5000),
    server="event_streams",
    expect_log="events came true, timers ran true",
)
def event_streams_short_events_after_a_long_id() -> Page:
    return page(
        "let n = 0, ticks = 0;"
        f"const es = new EventSource('{SERVER}long-id'); es.onmessage = (e) => {{ n++; }};"
        " setInterval(() => ticks++, 50);"
        " setTimeout(() => console.warn('events came ' + (n > 0) + ', timers ran ' +"
        " (ticks > 20)), 4000);"
    )


@case(
    "A stream of one line that does not end: the object fails when the line passes 64 MiB, and "
    "its memory goes",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=real_run(8000),
    server="event_streams",
    expect_log=("larger than 67108864 bytes", "ended with error"),
)
def event_streams_endless_line() -> Page:
    return page(
        f"const es = new EventSource('{SERVER}endless-line');"
        " es.onerror = () => console.warn('ended with error, state ' + es.readyState);"
    )


@case(
    "100,000 `new BroadcastChannel()` that the page keeps: each channel is a port of the budget "
    "(65,536), so the constructor throws `RangeError` past the limit and the page goes on; "
    "channels that nobody keeps do not reach it (the collector frees them)",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(1000),
    expect_log=("message ports are live", "tried 100000, RangeError true"),
)
def event_streams_hundred_thousand_channels() -> Page:
    return page(
        "const kept = []; let thrown = 0, last = '';"
        "for (let i = 0; i < 100000; i++) {"
        " try { kept.push(new BroadcastChannel('c' + (i % 7))); } catch (e) {"
        " thrown++; last = e.name; } }"
        " console.warn('tried ' + (kept.length + thrown) + ', ' + last + ' ' + (thrown > 0));"
    )


@case(
    "A storm of messages on one channel between the document and 8 workers (each posts 5,000 "
    "messages of 100 bytes to the other 8): the budget of waiting messages refuses what does not "
    "fit, the loops end, and the page's timers go on",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=real_run(8000),
    expect_log="storm over",
)
def event_streams_message_storm() -> Page:
    worker = (
        "const c = new BroadcastChannel('storm'); let n = 0; c.onmessage = () => { n++; };"
        " for (let i = 0; i < 5000; i++) c.postMessage('x'.repeat(100));"
        " setTimeout(() => close(), 3000);"
    )
    return page(
        "const c = new BroadcastChannel('storm'); let n = 0, ticks = 0;"
        " c.onmessage = () => { n++; };"
        f"const url = URL.createObjectURL(new Blob([{json.dumps(worker)}]));"
        "for (let i = 0; i < 8; i++) new Worker(url);"
        "for (let i = 0; i < 5000; i++) c.postMessage('x'.repeat(100));"
        " setInterval(() => ticks++, 50);"
        " setTimeout(() => console.warn('storm over, received ' + (n > 0) + ', timers ' +"
        " (ticks > 20)), 6000);"
    )
