# ADR 0072: `WebSocket`, `EventSource` and `BroadcastChannel`

- Status: accepted (M27 step 2: sections 1 to 7, `WebSocket`; step 3 adds `EventSource` and
  `BroadcastChannel`)
- Date: 2026-12-28
- Applies to: `crates/net/src/websocket/` (`mod.rs`, `dial.rs`, `head.rs`, `pump.rs`,
  `shared.rs`), `swb_net::Loader::open_socket`, `swb_net::Fetcher::socket_dialer`,
  `crates/web/src/web_socket.rs`, `crates/web/src/live_table.rs`, `CloseEvent` in
  `crates/web/src/events/misc.rs`, `crates/web/idl/html.idl`
- Source of the design: the swb-macos fork (CONTRIBUTORS.md), commit `9c082ed4` (its ADR
  0165). The code is adapted; every value is measured again in Chromium 148 on Linux with
  the probe tool (`tools/probes/websocket.json`, step 1). The fork's values are Chrome 159 on
  macOS. No source of another browser was read.

## Context

Pages with chats, live scores, prices and "now playing" data keep a connection to their
server. swb had no `WebSocket` for pages (only the automation server spoke the protocol). The
1.fm page's Socket.IO client opens one for its "now playing" data, and Chromium's replay of
that page refuses it.

A connection that stays open is new for swb: it has no end that a loop can wait for, the
server decides when data comes, and the page can be slower than the server.

## Decision

### 1. The connection of a `WebSocket` is in `swb-net`

`Loader::open_socket` gives a `Socket` to the page or the worker. The runtime only takes
events from it (`next_event`) and gives it messages (`send`, `close`). No call waits for the
network.

- **The handshake** is HTTP/1.1 on a TCP connection of its own, written and read by swb
  (`head.rs`): `tungstenite`'s client handshake would accept an extension that nobody asked
  for. `rustls` has the TLS configuration of the other requests (`socket_tls`), so there is
  one certificate policy. The cookies go through the same code as those of a `fetch()`
  (`HttpOnly`, `SameSite`, partitions); a `Set-Cookie` of the answer is stored only after a
  good handshake (measured: not for a 404). The request has `Origin` (`null` for an opaque
  origin), `User-Agent`, `Pragma` and `Cache-Control: no-cache`, in Chromium's order. A
  redirect or another status than 101 fails. The answer must have `Upgrade`, `Connection`, the
  right `Sec-WebSocket-Accept`, and a subprotocol that the page offered (a server that
  selects none, or one that was not offered, fails the connection, as in Chromium). The bad
  ports of the Fetch standard are blocked. An HTTP proxy gets a `CONNECT`.
- **The frames** are those of `tungstenite`, on a stream that never blocks. When a server
  sends a broken frame, swb answers with a close frame with the code 1002 and the reason that
  Chromium gives (`protocol_reason` in `pump.rs`).
- **Tests** give a fetcher another dialer: `SocketDialer::to_address` sends every connection
  to one local address and keeps the URL in the handshake. `swb-automation`'s
  `websocket_probe.rs` uses it with a Rust version of the probe tool's socket server
  (`tests/common/probe_socket.rs`).

### 2. Threads

A thread per socket would be a thread that sleeps for hours. A handshake runs on a short-lived
thread (at most 6 of a page at a time, the others wait in a queue); those threads look every
20 ms whether the page has closed the socket (Chromium ends the TCP connection of a socket
that is still connecting within 30 ms of `close()`; measured, `ws-no-answer`). The look-up of
the host name in the system resolver cannot be stopped: a dial thread whose socket was closed,
or whose page has gone, ends when the look-up returns (at the latest at the resolver's own
time limit, seconds). An open socket
goes to the one pump thread of the process, which waits in `poll()` (`rustix`, the feature
`event`) for all of them, reads and writes without blocking, and gives each socket at most
256 KiB to read and 256 KiB to write per turn: a fast server and a page that queued 64 MiB
both wait for the next round. It starts with the first socket. TLS does not use `rustls::Stream`: that one
reads only after it has written everything, so two sides that both send would wait for each
other, and `poll` would report data again and again.

### 3. Limits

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
| Connecting (TCP), the handshake | 15 s, 60 s | failure |
| The answer to a close frame | 60 s | the end with 1006 |
| The server's TCP close after both close frames | 2 s | the end, clean |
| Pings of a server that the page's socket has not answered | bounded | failure |
| What waits to be sent when the page has gone | 2 s | the connection ends |

The reason for 64 and 128, restated for Linux: all tabs of swb are one process, and a process
has a soft limit of open files (1024 on a default login; `ulimit -n`; the hard limit is
larger). A socket takes one file. The HTTP pool, the fonts, the media files and the GPU
process take files of the same limit, and a page that opens 1,000 sockets must not leave
`fetch()` without a file. 128 for the process is an eighth of 1024; 64 for a page is a half of
that. Chromium's limit is 255 for one renderer process; swb has one process for all tabs. The
pump uses `poll`, which has no limit of its own (the number of a file may be above 1023). A
place is free when the connection has ended, not at the call of `close()`.

The warnings about a failed or refused connection go to the log 20 times in a process, then
to the debug level: a page or a server can make any number of them. The page's console has a
line for each failed socket (`WebSocket connection to 'URL' failed`), as Chromium has.

A task takes one event from a connection. The next task is queued after the listeners ran, so
timers, input and frames get their turns. A page that is slower than its server leaves the
rest in the connection, whose reading stops: TCP holds the server back.

### 4. The life of an object

`LiveTable` has the objects that are not closed. The collector keeps an object with a queued
task, and by the rule of the standard
(<https://websockets.spec.whatwg.org/#garbage-collection>): a `WebSocket` while a listener
can hear its next events (a `CONNECTING` one: `open`, `message`, `error` or `close`; an `OPEN`
one: `message`, `error` or `close`; a `CLOSING` one: `error` or `close`), or while it has data
to send. A `WebSocket` that the collector frees closes its connection without a code. The
sockets of a document that has gone, of a worker that ended and of a page that closed end with
the code 1001 and without events ("make disappear").

### 5. Behaviour is that of Chromium 148

`crates/automation/tests/websocket_probe.rs` runs the 31 cases of `tools/probes/websocket.json`
in swb and compares each query with the value of Chromium 148
(`crates/engine/tests/data/websocket.json`). The measurements that the code follows:

- A URL with a fragment throws a `SyntaxError`. `http:` and `https:` become `ws:` and
  `wss:`. The messages of the errors are those of Chromium. A subprotocol with a character
  that is no token is shown with `\uXXXX` for each UTF-16 unit that is no printable ASCII.
- A failure fires `error`, then `close` with 1006 (`wasClean` false). The end of the TCP
  connection without a close frame fires only `close`. A close frame with the code 1005 on the
  wire is a failure; an empty close payload gives 1005 and is clean.
- `send()` in `CONNECTING` throws `InvalidStateError`. After `close()` no message is
  delivered, and `send()` only adds to `bufferedAmount`, also at `readyState` 3. A lone
  surrogate is sent as U+FFFD.
- `close()` before the answer fails the connection (`error`, `close` 1006).
- A reason without a code checks the code 0 (`InvalidAccessError`).

Departures (each is a row of `DEPARTURES` of the test or a systematic change listed at its
head):

- **No `permessage-deflate`.** Chromium offers `permessage-deflate; client_max_window_bits`;
  swb offers no extension, so `extensions` is always empty, and a server that answers with an
  extension fails the connection (Chromium accepts `permessage-deflate`). The handshake log
  of the probe has no `Sec-WebSocket-Extensions` header for swb.
- **No `Accept-Language` in the handshake.** The measured Chromium 148 sends none; the fork's
  Chrome 159 did.
- **A host with a space**: `new WebSocket('ws://a b/')` throws in swb, as the URL standard
  says; Chromium escapes the space.
- **The close frame for a wrong frame of the server.** For the codes that no frame may have
  (1005, 999) `tungstenite` answers with 1002 and "Protocol violation" before swb can; Chromium
  sends 1002 without a reason, or echoes 999. Invalid UTF-8 in a close frame gets the reason of
  a text frame. The page sees the same end (`error`, `close` 1006).
- **Mixed content** follows the origin of the document alone, not that of its ancestors (swb
  has no other check).

### 6. `ws:` from an `https:` page

`new WebSocket('ws://…')` in a document or worker of an `https:` origin throws a
`SecurityError` ("An insecure WebSocket connection may not be initiated from a page loaded over
HTTPS."), except for potentially trustworthy hosts (loopback addresses, `localhost`). The probe
tool has no TLS, so this rule is not measured in Chromium 148: it is the rule that the fork
measured by hand in Chrome 159. `crates/engine/tests/sockets.rs` tests it with a fetcher whose
pages are all `https:`.

### 7. Replays, tests and virtual time

- **A page without a live network** (a replay, a test fetcher: `Fetcher::socket_dialer` is
  `None`) gets a failed connection in its next task: `error`, then `close` with 1006. The order
  does not depend on time. Chromium's replay refuses the socket as well, and the 1.fm page's
  Socket.IO client ends with `websocket error` in both. `swbtools record` and `extend` let
  sockets through and record nothing of them.
- **Virtual time with a live network**: a socket that connects is work of the page, as a
  request is, so the clock stands, at most for the limits of the connection and the handshake
  (15 s and 60 s): `wait_until_idle` counts it as it counts a pending `fetch()`. Chromium's
  `load` event does not wait for a socket. An open socket is not: the clock goes on, and
  `wait_until_idle` does not wait for it. When a message arrives is then not reproducible.
- **A worker in virtual time** has no wake-up from the network between its turns, so its
  sockets of a live network fail at once.

## Consequences

- `rustix` (`poll`) and `tungstenite` are direct dependencies of `swb-net`.
- The ADR 0028 note about the 1.fm page (no `WebSocket`, a timeout of the Socket.IO client)
  is out of date: the client now ends with `websocket error` and does not poll, as Chromium's
  replay does.
- Missing: `permessage-deflate`, `WebSocketStream`, SOCKS and HTTPS proxies for sockets, a race
  between IPv6 and IPv4 addresses (they are tried in order), and the check of an `http:`
  ancestor of an `https:` frame.
- The IDL was written from the known interfaces and compared with Chromium 148, not with the
  text of the standard.
- Sections 8 and following (`EventSource`, `BroadcastChannel`) come with M27 step 3.
