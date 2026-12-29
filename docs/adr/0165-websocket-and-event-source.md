# ADR 0165: `WebSocket`, `EventSource` and `BroadcastChannel`

- Status: accepted (2026-12-23)
- Since the merge of 2026-12-29 the parts that ADR 0072 covers too follow ADR 0072; this ADR holds for the rest
  (docs/port-differences.md, "Features that began here and that the original has now")
- Applies to: `crates/net/src/websocket/`, `swb_net::Loader::open_socket`, `crates/web/src/web_socket.rs`,
  `event_source.rs`, `broadcast_channel.rs`, `live_table.rs`, `message_port/channels.rs`,
  `swb_engine::Page::set_broadcast_group`

## Context

Pages with chats, live scores, prices and "now playing" data keep a connection
to their server. swb had no `WebSocket`, no `EventSource` and no
`BroadcastChannel`. Chrome, Firefox and Safari
have all three. The interfaces are new on all systems; nothing else changes on
Linux.

A connection that stays open is new for swb: it has no end that a loop can wait
for, the server decides when data comes, and the page can be slower than the
server.

## Decision

### 1. The connection of a `WebSocket` is in `swb-net`

`Loader::open_socket` gives a `Socket` to the page or the worker. The runtime only
takes events from it (`next_event`) and gives it messages (`send`, `close`). No
call waits for the network.

- **The handshake** is HTTP/1.1 on a TCP connection of its own. `rustls` has the
  TLS configuration of the other requests, so there is one certificate policy.
  Cookies go through the same code as those of a `fetch()` (`HttpOnly`,
  `SameSite`, partitions), and a `Set-Cookie` of the answer is stored if the
  handshake succeeds. The request has `Origin` and `User-Agent`. A redirect or
  another status than 101 is a failure. The bad ports of the Fetch standard are
  blocked. An HTTP proxy gets a `CONNECT`.
- **The frames** are those of `tungstenite`, which the automation server uses
  already, on a stream that never blocks.

### 2. One thread for all open sockets

A thread per socket would be a thread that sleeps for hours. A handshake runs on a
thread (at most 6 of a page at a time); an open socket goes to the one pump thread
of the process, which waits in `poll()` for all of them. The pump gives each socket
at most 256 KiB per turn. It starts with the first socket.

### 3. Requests of an `EventSource` are `fetch()` requests

The stream is the body of an API request in stream mode (ADR 0058 section 5): the
same pool, cookies, CORS check, budget and back pressure. `Request::event_stream`
lets `Last-Event-ID` cross origins without a preflight, as the standard says. The
bodies do not count as work that the page's loops wait for.

### 4. Limits

| What | Limit | Past it |
|---|---|---|
| Sockets of a page with its workers | 64 | the new one fails |
| Sockets of the process | 128 | the new one fails |
| Handshakes of a page at a time | 6 | the others wait |
| A message from the server | 64 MiB | the connection fails |
| Messages that wait for the page, per socket | 4 MiB | the reading stops until 2 MiB |
| Messages that wait for a page, all sockets, with the parts of the message that each is reading | 128 MiB | the connection that needs more fails |
| Messages that a page has given and that are not sent, all sockets | 64 MiB | the connection fails |
| The head of the handshake's answer | 64 KiB | failure |
| Connecting, the handshake | 15 s, 60 s | failure |
| The answer to a close frame | 60 s | the end with 1006 |
| The server's TCP close after both close frames | 2 s | the end, clean |
| `EventSource` objects of a runtime that are not closed | 256 | the new one fails |
| `EventSource` streams of a page | 32 (the streaming bodies of ADR 0058) | a new try after the reconnection time |
| An event of an `EventSource` | 64 MiB | the stream fails |
| `retry` of an `EventSource` | 100 ms to a day | the nearest of the two |

macOS gives a process 256 open files by default, and all tabs are one process: so
64 and 128, not Chromium's 255 per page. A place is free when the connection has ended,
not at the call of `close()`.

A task takes one event from a connection. The next task is queued after the
listeners ran, so timers, input and frames get their turns. A page that is slower
than its server leaves the rest in the connection, whose reading stops: TCP holds the
server back.

### 5. The life of an object

`LiveTable` has the objects that are not closed. The collector keeps an object with
a queued task, and by the rules of the standards: a `WebSocket` while a listener can
hear its next events or while it has data to send, an `EventSource` that is not closed
and has a listener.
A `WebSocket` that the collector frees closes its connection without a code. Those of
a document that has gone, a worker that ended and a page that closed end with the code
1001 and without events.

### 6. `BroadcastChannel` is an entry of the port hub

A channel has the queue, the tasks, the budget and the mails between threads of a
`MessagePort` (ADR 0031, ADR 0057), without a partner. The hub finds the channels by the
storage key of the document (origin and partition) and the name. An opaque origin has a
key of its own.

**Between tabs.** All tabs are in one process, so their hubs form a `BroadcastGroup`
(`Page::set_broadcast_group`, which the window calls). A message goes to one hub after
the other; no code holds the locks of two. A page without a group (tests, headless mode)
is alone.

### 7. Behaviour is that of Chromium 159

Measured by hand in Chrome 159 with a server on 127.0.0.1, because the probe tool has no
server for sockets. `crates/engine/tests/sockets.rs` has the values. Where the standards and
Chrome allowed more than one reading:

- A URL with a fragment throws a `SyntaxError`. The `http:` and `https:` schemes are allowed.
- A failure fires `error`, then `close` with 1006. The end of the TCP connection without a
  close frame fires only `close`.
- After `close()` no message is delivered. `send()` then only adds to `bufferedAmount`.
- `new WebSocket('ws://…')` in a page of an `https:` origin throws a `SecurityError`,
  except for loopback addresses.
- An `EventSource` ends (`readyState` 2) on another status than 200, another type and a CORS
  failure. It connects again after the end of the stream and after network errors.

### 8. Replays, tests and virtual time

- **A page without a live network** (a replay, a test fetcher) gets a failed connection in
  its next task: `error`, then `close` with 1006. The order does not depend on time. An
  `EventSource` reads a recorded stream whole and fails without a record.
- **Virtual time with a live network**: a socket that connects is work of the page, as a
  request is, so the clock stands. An open socket or stream is not: the clock goes on, and
  `wait_until_idle` does not wait for it. When a message arrives is then not
  reproducible.
- **A worker in virtual time** has no wake-up from the network between its turns, so its
  sockets and streams of a live network fail at once.
- `swbtools record` and `extend` let sockets through and record nothing of them.

## Consequences

- `rustix` is a direct dependency of `swb-net` (`poll`). It was in the tree already.
- Missing: `permessage-deflate` (`extensions` is empty), `WebSocketStream`, SOCKS and HTTPS
  proxies for sockets, a race between IPv6 and IPv4 addresses (they are tried in order),
  and the check of an `http:` frame in an `https:` page for mixed content (only the document's
  own origin counts).
- The IDL was written from the known interfaces and compared with the members in Chrome 159,
  not with the current text of the standards.
- `BroadcastChannel` does not reach another process of swb.
