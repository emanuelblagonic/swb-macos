# ADR 0072: `WebSocket`, `EventSource` and `BroadcastChannel`

- Status: accepted (M27 step 2: sections 1 to 7, `WebSocket`; M27 step 3: sections 8 to 10,
  `EventSource` and `BroadcastChannel`)
- Date: 2026-12-28
- Applies to: `crates/net/src/websocket/` (`mod.rs`, `dial.rs`, `head.rs`, `pump.rs`,
  `shared.rs`), `swb_net::Loader::open_socket`, `swb_net::Fetcher::socket_dialer`,
  `crates/web/src/web_socket.rs`, `crates/web/src/event_source.rs`,
  `crates/web/src/broadcast_channel.rs`, `crates/web/src/message_port/channels.rs`,
  `crates/web/src/live_table.rs`, `CloseEvent` in `crates/web/src/events/misc.rs`,
  `swb_net::Request::event_stream`, `crates/web/idl/html.idl`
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

The reason for 64 and 128, restated for Linux: all pages of swb are one process, and a process
has a soft limit of open files (1024 on a default login; `ulimit -n`; the hard limit is
larger). A socket takes one file. The HTTP pool, the fonts, the media files and the GPU
process take files of the same limit, and a page that opens 1,000 sockets must not leave
`fetch()` without a file. 128 for the process is an eighth of 1024; 64 for a page is a half of
that. Chromium's limit is 255 for one renderer process; swb has one process for all pages. The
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
- **`Accept-Language` in the handshake.** The measured Chromium 148 (headless, driven by the
  probe) sends none; Chrome 159 does, with a profile of its own, and so does swb since the merge
  of 2026-12-29.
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

### 8. `EventSource`

`crates/web/src/event_source.rs`; the parser follows HTML §9.2
(<https://html.spec.whatwg.org/multipage/server-sent-events.html>).

- **The stream is the body of a `fetch()` in parts** (ADR 0058 section 5): the same loader,
  cookies, CORS check, memory budget and back pressure, with `Accept: text/event-stream`,
  `Cache-Control: no-cache` and `Last-Event-ID`, and `mode: cors`, `credentials: same-origin`
  (`include` with `withCredentials`). The request has `Request::event_stream`: the browser
  sets its `Cache-Control` and `Last-Event-ID`, not a script, so they ask for no CORS preflight
  (measured, `es-cross-origin-reconnect`: none in Chromium 148). The page's task for an object
  takes at most 16 parts of 64 KiB and fires one event, then queues the next task.
- **The answer** opens the object only for the status 200 and the type `text/event-stream`
  (case does not matter; a parameter does not matter, except `charset`, which must be UTF-8:
  `charset=iso-8859-1` ends the object in Chromium 148, a measured rule that the standard does
  not have). Another status or type ends it (`readyState` 2, one `error`), and so does a CORS
  failure (the console says why, as Chromium's does). A redirect is followed. A network error
  and the end of the stream fire `error`, set `readyState` to 0 and connect again after the
  reconnection time: 3 s, or the last `retry` of the stream clamped to 100 ms .. one day (`retry:
  0` must not make a loop without a pause).
- **The parser** reads lines ended by CR, LF or CRLF in parts of any size, a byte order mark at
  the start of the stream only, the fields `data`, `event`, `id` and `retry` (digits only), and
  comments. An `id` with NUL is ignored. The text is decoded as UTF-8 with U+FFFD for bad
  bytes. `Last-Event-ID` is the id of the last complete block, so an event that did not end is
  lost with its id. A `MessageEvent` has `data`, `origin` (that of the stream's last URL) and
  `lastEventId`; an event with another name than `message` goes to the listeners of that name.
- **Limits.** 256 objects that are not closed in a runtime (the next one fails at once, with a
  warning that appears 20 times in a process); 32 streams in a page (ADR 0058: bodies in stream
  mode; a response past it is cancelled and the object connects again later); 64 MiB for one
  event or one line that has not ended (the object fails); the events of one id share its
  string (the fork's review found gigabytes for short events after a long `id`); at most 16
  parts of 64 KiB per task.
- **Life.** The collector keeps an object that is not closed and has any listener or handler
  (the names of the events are the server's, so any listener can hear one). An object that
  nothing keeps is freed, and its body is cancelled. A closed object, a document that goes
  (a removed frame, a navigation), a worker that ends and a page that is dropped end the
  object without an event. Chromium fires one `error` at the object of a removed frame (a
  listener in another window hears it); swb does not (departure of `es-in-a-removed-frame`).
  When the user stops the loading of a page, the objects whose request is in flight close
  without an event (`drop_requests`); Chromium's behaviour there is not measured.
- **Replays** (a fetcher without a network): a recorded stream arrives whole (the body of a
  request in virtual time or without a live network) and its end is the end of the stream, so
  the object reconnects as for a real end; a URL without a record ends the object (the error
  of the fixture is final). **Virtual time**: the request is work of the page like a `fetch()`;
  once the head is there, the stream is not (`open_alone` reads outside the table of bodies).
  A worker in virtual time has no wake-up for parts, so its streams of a live network fail at
  once.
- **Tests**: `swb-automation`'s `event_source_probe.rs` runs the 18 cases of
  `tools/probes/event-source.json` in swb against the simulated probe server (`answers`,
  `parts`, `hold_ms` and `cut` through `Fetcher::fetch_stream`) and compares them with the
  values of Chromium 148 (`crates/engine/tests/data/event-source.json`); `crates/engine/tests/
  sockets.rs` has the real network path (reconnection with `Last-Event-ID`, failures, the
  collector, documents, workers, limits, replays, virtual time); the hostile cases are in
  `tools/swbtools/hostile_cases/event_streams.py`.

### 9. `BroadcastChannel`

`crates/web/src/broadcast_channel.rs` and `crates/web/src/message_port/channels.rs`
(<https://html.spec.whatwg.org/multipage/web-messaging.html#broadcasting-to-other-browsing-contexts>).

- **A channel is an entry of the port hub** (ADR 0031, ADR 0057) without a partner: it has the
  queue, the tasks, the byte budget and the mails between threads of a `MessagePort`. The hub
  finds the channels of a name by the storage key of the document: its origin, and for a
  third-party frame the top-level site too (the key of `localStorage`). A document with an
  opaque origin and a worker with a `data:` URL have a key of their own, so a sandboxed frame
  reaches nobody (measured: `bc-sandboxed-frame`). A worker has the key of its owner.
- **`postMessage()`** serializes the value at the call (`DataCloneError` for a value that cannot
  be cloned; the transfer list is ignored: the method has one argument) and delivers one task
  to every other open channel of the same key and name in the documents and workers of the
  page, frames included, in the order of the posts. The sender gets nothing. The receivers are
  those that are open at the call; a channel opened later does not get the message. `origin` is
  that of the sender. A message counts in the budget of the sender once per receiver (each
  deserializes it); if the budget cannot hold a copy for every receiver, none gets the message
  (Chromium has no such budget and delivers to all; a departure that only a hostile page sees). A closed channel throws `InvalidStateError` before it serializes.
- **Life.** `close()`, and the collector freeing the object, remove the entry and the messages
  that wait. The collector keeps a channel that has a `message` or `messageerror` listener and is
  not closed, because another document can always reach it.
- **Limits**: a channel is one place of the 65,536 ports of a runtime's budget
  (`RangeError: Too many message ports`); the messages are those of a `MessagePort`
  (ADR 0057 section 6).
- **No tabs.** The fork's `BroadcastGroup` (`Page::set_broadcast_group`) reached other tabs of
  one process. swb has one page per window and no plan for messages between pages, so a
  channel reaches the documents and workers of its page only.
- **Tests**: `broadcast_probe.rs` runs the 19 cases of `tools/probes/broadcast-channel.json`
  against Chromium 148's values (departures: the geometry interfaces are not cloned, a lone
  surrogate in the name); `crates/engine/tests/sockets.rs` has frames, workers, a sandbox,
  the collector and separate pages; the hostile cases have 100,000 channels and a storm with 8
  workers.

### 10. Closes the backlog items

The `EventSource` and `BroadcastChannel` rows of the roadmap backlog (the ADR 0031 section 13
departure "no `BroadcastChannel`" and the `/bc` row of `worker_global.rs`) are gone: the
`message_channel.rs` and `frames/messages.rs` tables have no row for them.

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
- A closed `EventSource` ends its connection when its server sends or closes (ADR 0058
  section 5: a loader thread in a blocking read cannot be woken). A server that sends nothing
  for an hour keeps the socket for an hour; at most 32 streams of a page and 32 detached ones
  hold threads.
