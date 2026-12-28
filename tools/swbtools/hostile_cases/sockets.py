"""`WebSocket` in a hostile page and against a hostile server (M27 step 2, ADR 0072), in real
time against the local server of mode `sockets` (`serve_socket`; the path decides):

- 10,000 `new WebSocket()` in a loop (at most 64 sockets of a page exist, the rest fail at
  once), also in a worker;
- 1 GiB of `send()` calls on a socket that is connecting and on one that is closing (the
  bytes only count, no memory holds them), and on an open one (the queue fills at 64 MiB and
  the connection ends);
- a server that floods, and a page that does not take the messages (the reading stops at 4
  MiB, then TCP stops the server), and a page that keeps every message;
- handshakes that never answer (at most 6 dials at a time; a `close()` ends the thread);
- storms of sockets that open and close: from the page, and from the server.

Limits: ADR 0072 section 3 (sockets, dials, message size, the inbox, the byte budgets, the
time limits). The page finds the port in the text `__PORT__`.
"""

import socketserver
import time

from swbtools.hostile_cases.core import Page, case, doc, real_run
from swbtools.probe_socket import FrameParser, accept_key, encode_frame

SERVER = "ws://127.0.0.1:__PORT__/"

HOLD_S = 20.0
"""How long the server floods or holds a connection (the cases end earlier)."""

CHUNK = 64 << 10
"""The payload of a frame of `/flood`."""


def _headers(request: list[str]) -> dict[str, str]:
    """The request headers by lower-case name."""
    out = {}
    for line in request[1:]:
        name, _, value = line.partition(":")
        out[name.strip().lower()] = value.strip()
    return out


def serve_socket(handler: socketserver.StreamRequestHandler, request: list[str]) -> None:
    """The answers of the mode `sockets`: `/never` reads the request and holds the connection
    (a handshake that never answers); `/open` accepts and stays silent; `/flood` accepts and
    sends binary frames of 64 KiB as fast as the client takes them, for `HOLD_S`; `/mute`
    accepts and never reads (the client's data fills the TCP buffers); `/bounce` accepts and
    sends a close frame at once (the client answers, the server ends TCP). `/open` and `/bounce`
    answer the client's close frame and ping frames."""
    path = request[0].split(" ")[1] if request else ""
    if path.startswith("/never"):
        time.sleep(3600)
    key = _headers(request).get("sec-websocket-key")
    if key is None:
        return
    head = (
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
        f"Sec-WebSocket-Accept: {accept_key(key)}\r\n\r\n"
    )
    handler.wfile.write(head.encode("latin-1"))
    handler.wfile.flush()
    if path.startswith("/flood"):
        chunk = encode_frame(2, b"x" * CHUNK)
        deadline = time.monotonic() + HOLD_S
        while time.monotonic() < deadline:
            handler.wfile.write(chunk)
        return
    if path.startswith("/mute"):
        time.sleep(HOLD_S)
        return
    handler.connection.settimeout(HOLD_S)
    if path.startswith("/bounce"):
        handler.wfile.write(encode_frame(8, (1000).to_bytes(2, "big") + b"bounce"))
        handler.wfile.flush()
    _answer_frames(handler, close_sent=path.startswith("/bounce"))


def _answer_frames(handler: socketserver.StreamRequestHandler, close_sent: bool) -> None:
    """Reads the client's frames until the connection ends or a close frame comes (answered
    with the same payload unless the server sent its close frame already, then the handler
    ends and with it the TCP connection); pings get their pong, other frames are dropped."""
    parser = FrameParser()
    while data := handler.connection.recv(65536):
        for frame in parser.feed(data):
            if frame.opcode == 8:
                if not close_sent:
                    handler.wfile.write(encode_frame(8, frame.payload))
                    handler.wfile.flush()
                return
            if frame.opcode == 9:
                handler.wfile.write(encode_frame(10, frame.payload))


def page(script: str) -> Page:
    return Page(doc(f"<p>sockets</p><script>{script}</script>"))


@case(
    "10,000 `new WebSocket()` in a loop against a server that accepts: a page has at most 64 "
    "sockets, the others end at once with `error` and `close` 1006; the page goes on",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(4000),
    server="sockets",
    expect_log=("too many WebSocket connections", "constructed 10000"),
)
def sockets_ten_thousand_constructors() -> Page:
    # The failed sockets write a console line each, and the document's console keeps the
    # first 1,000 lines: the page says that it is done before the first task runs.
    return page(
        "const all = [];"
        f"for (let i = 0; i < 10000; i++) all.push(new WebSocket('{SERVER}open'));"
        " console.warn('constructed ' + all.length);"
    )


@case(
    "A worker that makes 10,000 `new WebSocket()` and is ended after a second: the sockets of "
    "a worker share the limits of its page, and the end of the worker closes them (the "
    "console keeps 1,000 lines, so the page says that it started)",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(5000),
    server="sockets",
    expect_log=("too many WebSocket connections", "worker started"),
)
def sockets_worker_constructors() -> Page:
    worker = f"for (let i = 0; i < 10000; i++) new WebSocket('{SERVER}open');"
    return page(
        f'const w = new Worker(URL.createObjectURL(new Blob(["{worker}"])));'
        " console.warn('worker started');"
        " setTimeout(() => w.terminate(), 1000);"
    )


@case(
    "1 GiB of `send()` calls (1 MiB each) on a socket that is connecting (an error each), "
    "on one that is closing (the bytes only count in `bufferedAmount`), and on an open one "
    "whose server does not read (the queue holds 64 MiB, then the connection ends)",
    time_limit_s=35,
    rss_limit_mib=1024,
    swb_args=real_run(9000),
    server="sockets",
    expect_log="sent: connecting 1024 errors, closing 1024 MiB counted, open ended",
)
def sockets_send_a_gigabyte() -> Page:
    return page(
        "const big = 'x'.repeat(1 << 20); let errors = 0, counted = 0, ended = false;"
        f"const c = new WebSocket('{SERVER}never');"
        "for (let i = 0; i < 1024; i++) { try { c.send(big); } catch (e) { errors++; } }"
        f"const k = new WebSocket('{SERVER}open');"
        "k.onopen = () => { k.close(1000); for (let i = 0; i < 1024; i++) k.send(big);"
        " counted = k.bufferedAmount / (1 << 20); };"
        f"const o = new WebSocket('{SERVER}mute'); o.onclose = () => ended = true;"
        "o.onopen = () => { for (let i = 0; i < 1024 && o.readyState === 1; i++) o.send(big); };"
        " setTimeout(() => console.warn('sent: connecting ' + errors + ' errors, closing ' +"
        " counted + ' MiB counted, open ' + (ended ? 'ended' : 'alive')), 6000);"
    )


@case(
    "A server that floods 64 KiB frames, and a page whose `message` listener does nothing "
    "with them for 5 s of tasks: the reading stops at 4 MiB of unread messages and TCP stops "
    "the server; the page keeps its turns for other tasks",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(6000),
    server="sockets",
    expect_log="timers ran true, messages true",
)
def sockets_flood_ignored() -> Page:
    return page(
        "let n = 0, ticks = 0;"
        f"const s = new WebSocket('{SERVER}flood'); s.binaryType = 'arraybuffer';"
        "s.onmessage = () => { n++; };"
        " setInterval(() => ticks++, 50);"
        " setTimeout(() => console.warn('timers ran ' + (ticks > 20) + ', messages ' + (n > 0)),"
        " 4000);"
    )


@case(
    "A server that floods and a page that keeps every message as an `ArrayBuffer`: the "
    "script's memory limits end the page's growth, not the machine's memory",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=real_run(8000),
    server="sockets",
    expect_log="kept some",
)
def sockets_flood_kept() -> Page:
    return page(
        "const kept = [];"
        f"const s = new WebSocket('{SERVER}flood'); s.binaryType = 'arraybuffer';"
        "s.onmessage = (e) => { kept.push(e.data); };"
        " setTimeout(() => console.warn(kept.length > 0 ? 'kept some' : 'kept none'), 6000);"
    )


@case(
    "100 handshakes that never answer, then a `close()` of each after 1 s: at most 6 dial "
    "at a time, the others wait; each close ends the connection attempt at once, so all "
    "100 `close` events come without the 60 s time limit of a handshake",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(6000),
    server="sockets",
    expect_log="closed 100",
)
def sockets_handshakes_never_answer() -> Page:
    return page(
        "let closed = 0;"
        "const all = Array.from({length: 100}, () => {"
        f" const s = new WebSocket('{SERVER}never');"
        " s.onclose = () => closed++; return s; });"
        " setTimeout(() => all.forEach((s) => s.close()), 1000);"
        " setTimeout(() => console.warn('closed ' + closed), 3000);"
    )


@case(
    "A storm of sockets that the page opens and closes at once, 3,000 times in sequence: "
    "each place is free again after its end",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=real_run(25000),
    server="sockets",
    expect_log="page storm 3000 at",
)
def sockets_open_close_storm() -> Page:
    return page(
        "let n = 0;"
        "function next() { if (n % 500 === 0) console.warn('page storm ' + n + ' at ' +"
        " Math.round(performance.now())); if (n === 3000) return;"
        f" n++; const s = new WebSocket('{SERVER}open');"
        " s.onopen = () => s.close(1000); s.onclose = next; }"
        "next();"
    )


@case(
    "A storm of sockets whose server closes at once, 3,000 times in sequence, and 8 of them in "
    "parallel: each close frame is answered, each place is free again after the end",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=real_run(25000),
    server="sockets",
    expect_log="server storm 3000 at",
)
def sockets_server_close_storm() -> Page:
    return page(
        "let n = 0, ended = 0;"
        "function next() { if (n >= 3000) return; n++;"
        f" const s = new WebSocket('{SERVER}bounce');"
        " s.onclose = () => { if (++ended % 500 === 0) console.warn('server storm ' + ended +"
        " ' at ' + Math.round(performance.now())); next(); }; }"
        "for (let i = 0; i < 8; i++) next();"
    )
