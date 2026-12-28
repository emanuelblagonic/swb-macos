"""The local HTTP server for the probe cases with resources."""

import contextlib
import json
import logging
import mimetypes
import select
import shutil
import socket
import threading
import time
from collections.abc import Sequence
from dataclasses import dataclass, replace
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from swbtools.live_stream import Connection, LiveServer, RecordError, file_recording
from swbtools.probe_cases import Case, ProbeError, Resource
from swbtools.probe_socket import Session, is_upgrade

log = logging.getLogger(__name__)


@dataclass
class Route:
    """What the case server answers for one URL path."""

    resource: Resource
    """The resource, with `$ORIGIN` and `$OTHER` replaced."""
    body: bytes
    content_type: str
    answers: tuple["Route", ...] = ()
    """The per-request answers of the resource (see `Resource.answers`)."""


# The request headers that the log of the case server keeps (the others
# differ between browsers and say nothing about CORS): the CORS and body
# headers, the Referer, and the headers of Fetch Metadata.
_LOGGED_HEADERS = (
    "accept",
    "authorization",
    "content-type",
    "last-event-id",
    "range",
    "referer",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
    "sec-fetch-user",
    "upgrade-insecure-requests",
)


class CaseServer:
    """A local HTTP server for the cases with resources: it serves a
    directory, answers each resource after its delay with its type, and
    forbids caching. It listens on two ports (two origins, `origin` and
    `other_origin`), answers every method, and logs the requests of each
    case folder. It runs on its own threads until `close`."""

    def __init__(self, directory: Path) -> None:
        self.routes: dict[str, Route] = {}
        """URL path to the answer; paths without a route are files."""
        self.requests: dict[str, list[dict[str, Any]]] = {}
        """Case folder to the log of its requests."""
        self.media_folders: set[str] = set()
        """The folders of the cases with `http: true`: their files are served
        with `Range` support and the log has `status` and `sent`."""
        self.ranges: dict[str, bool | str] = {}
        """Case folder to whether the server honors `Range` there (`False`:
        no, and no `Accept-Ranges`; `"ignore"`: no, with `Accept-Ranges`)."""
        self.serve: dict[str, str] = {}
        """Case folder to its hostile way of serving media files (a case's
        `serve`, M14 feature 10a)."""
        self.answered: dict[str, int] = {}
        """Case folder to the number of media answers so far (for the lies
        that start at the second answer)."""
        self.live: dict[str, LiveServer] = {}
        """URL path to the live stream that it serves (a case's `live`, M16
        step 1b)."""
        self.live_entries: list[tuple[dict[str, Any], Connection]] = []
        """The log entry of each live request and its connection: `__log` copies
        what the server has seen so far (`_live_fields`) into the entry."""
        self.counts: dict[str, int] = {}
        """URL path to the number of requests that a resource with `answers` has
        had since its case page was loaded (`OPTIONS` does not count)."""
        self._lock = threading.Lock()
        self._stop = threading.Event()
        self._sessions: dict[int, tuple[threading.Thread, socket.socket]] = {}
        self._holds: dict[int, threading.Thread] = {}
        """The handler threads that hold a body open (`hold_ms`)."""
        """The open WebSocket connections: `close` ends them."""
        self._httpds = [self._listen(directory, name) for name in ("main", "other")]
        for httpd in self._httpds:
            httpd.daemon_threads = True
            threading.Thread(target=httpd.serve_forever, daemon=True).start()

    def _listen(self, directory: Path, which: str) -> ThreadingHTTPServer:
        server = self

        class Handler(SimpleHTTPRequestHandler):
            def __init__(self, *args: Any, **kwargs: Any) -> None:
                super().__init__(*args, directory=str(directory), **kwargs)

            def _body(self) -> bytes:
                length = int(self.headers.get("Content-Length") or 0)
                return self.rfile.read(length) if length else b""

            def _send(
                self, status: int, headers: Sequence[tuple[str, str]], body: bytes, head: bool
            ) -> None:
                self.send_response(status)
                for name, value in headers:
                    self.send_header(name, value)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                if not head:
                    self.wfile.write(body)

            def _send_file(self, folder: str, entry: dict[str, Any] | None, head: bool) -> None:
                """Answers a file of a media case (`http: true`): `Range`
                requests get 206 (unless the case has `ranges: false`), the
                log entry gets the `status`, the `sent` body bytes and the
                `content_range`."""
                file = Path(self.translate_path(self.path))
                if not file.is_file():
                    self._send(404, [], b"", head)
                    if entry is not None:
                        with server._lock:
                            entry.update(status=404, sent=0)
                    return
                size = file.stat().st_size
                # Only media files are served in the hostile way (the helper
                # scripts and documents of a case as usual).
                media = file.suffix in (".mp4", ".webm", ".ogg", ".m4a", ".mp3", ".opus")
                serve = server.serve.get(folder) if media else None
                if serve in ("stall", "endless", "endless-skip"):
                    self._send_hostile(serve, file, entry, head)
                    return
                with server._lock:
                    earlier = server.answered.get(folder, 0)
                    server.answered[folder] = earlier + 1
                mode = server.ranges.get(folder, True)
                ranged = mode is True
                spec = _range_of(self.headers.get("Range"), size) if ranged else "full"
                headers = [("Content-Type", self.guess_type(str(file)))]
                # `"ignore"`: claims `Accept-Ranges` and answers 200.
                if mode is not False:
                    headers.append(("Accept-Ranges", "bytes"))
                if spec is None:
                    status, start, end = 416, 0, -1
                    headers.append(("Content-Range", f"bytes */{size}"))
                elif spec == "full":
                    status, start, end = 200, 0, size - 1
                else:
                    status, (start, end) = 206, spec
                    # The lies start at the second answer, so the file opens.
                    shown_start = start + int(serve == "lie-range" and earlier > 0)
                    shown_total = size + (earlier if serve == "lie-total" else 0)
                    headers.append(("Content-Range", f"bytes {shown_start}-{end}/{shown_total}"))
                length = max(0, end - start + 1)
                self.send_response(status)
                for name, value in headers:
                    self.send_header(name, value)
                self.send_header("Content-Length", str(length))
                self.end_headers()
                sent = 0
                try:
                    if not head and length:
                        with file.open("rb") as stream:
                            stream.seek(start)
                            while sent < length:
                                chunk = stream.read(min(1 << 20, length - sent))
                                if not chunk:
                                    break
                                self.wfile.write(chunk)
                                sent += len(chunk)
                finally:
                    if entry is not None:
                        # `__log` serializes the entries under the lock.
                        with server._lock:
                            entry.update(
                                status=status,
                                sent=sent,
                                content_range=dict(headers).get("Content-Range"),
                            )

            def _send_hostile(
                self, serve: str, file: Path, entry: dict[str, Any] | None, head: bool
            ) -> None:
                """Answers a media file in a hostile way (a case's `serve`):
                `stall` sends nothing and holds the connection for
                `HOSTILE_HOLD_S`; `endless` sends 200 without a length, the
                file, and holds the connection; `endless-skip` sends the file
                and then 64 KiB `free` boxes until the client closes."""
                sent = 0
                try:
                    if serve == "stall":
                        time.sleep(HOSTILE_HOLD_S)
                        return
                    self.send_response(200)
                    self.send_header("Content-Type", self.guess_type(str(file)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    if head:
                        return
                    data = file.read_bytes()
                    self.wfile.write(data)
                    self.wfile.flush()
                    sent = len(data)
                    if serve == "endless":
                        time.sleep(HOSTILE_HOLD_S)
                        return
                    box = (1 << 16).to_bytes(4, "big") + b"free" + bytes((1 << 16) - 8)
                    deadline = time.monotonic() + HOSTILE_HOLD_S
                    while time.monotonic() < deadline:
                        self.wfile.write(box)
                        sent += len(box)
                finally:
                    if entry is not None:
                        with server._lock:
                            entry.update(status=0 if serve == "stall" else 200, sent=sent)

            def _send_live(self, live: LiveServer, entry: dict[str, Any] | None) -> None:
                """Answers a request as a live stream (a case's `live`, M16 step
                1b): the head, the burst and the bit rate through
                `LiveServer.respond`, which keeps the connection to the end. The
                log entry gets what the server saw: `sent` (the body bytes),
                `sends`, `late` (sends that the client did not take on time),
                `closed_by` and `seconds`."""
                self.close_connection = True
                request = f"{self.requestline}\r\n{self.headers}\r\n"
                connection = Connection(request, time.monotonic())
                if entry is not None:
                    # `__log` shows the state of a running stream.
                    with server._lock:
                        server.live_entries.append((entry, connection))
                live.respond(self.connection, request, connection)

            def _serve(self) -> None:
                try:
                    self._answer()
                except (BrokenPipeError, ConnectionResetError):
                    # The browser gave up on the request (an abort).
                    log.debug("case server: client closed %s", self.path)

            def _answer(self) -> None:
                method = self.command
                path = self.path.split("?", 1)[0]
                body = self._body()
                folder = path.split("/")[1] if path.count("/") >= 2 else ""
                if path.endswith("/__log"):
                    with server._lock:
                        for logged, connection in server.live_entries:
                            logged.update(_live_fields(connection))
                        text = json.dumps(server.requests.get(folder, [])).encode()
                    self._send(200, [("Content-Type", "application/json")], text, method == "HEAD")
                    return
                entry = None
                if method == "GET" and path.endswith(".html"):
                    with server._lock:
                        server.requests[folder] = []
                        for counted in [p for p in server.counts if p.startswith(f"/{folder}/")]:
                            del server.counts[counted]
                elif path != "/favicon.ico":
                    entry = server._log(folder, which, self, path, body)
                live = server.live.get(path)
                if live is not None and method == "GET":
                    self._send_live(live, entry)
                    return
                route = server.routes.get(path)
                if route is None:
                    if method in ("GET", "HEAD") and folder in server.media_folders:
                        self._send_file(folder, entry, method == "HEAD")
                    elif method in ("GET", "HEAD"):
                        super().do_GET() if method == "GET" else super().do_HEAD()
                    else:
                        self._send(404, [], b"", False)
                    return
                if route.resource.delay_ms:
                    time.sleep(route.resource.delay_ms / 1000)
                if (
                    route.resource.socket is not None
                    and method == "GET"
                    and is_upgrade(self.headers)
                ):
                    self._socket(route, entry)
                    return
                if method == "OPTIONS":
                    status, headers = server._options_answer(route.resource, self.headers)
                    self._send(status, headers, b"", False)
                    return
                if route.answers:
                    route = server._answer_for(path, route, entry)
                    if route.resource.delay_ms:
                        time.sleep(route.resource.delay_ms / 1000)
                headers = list(route.resource.headers)
                if not any(name.lower() == "content-type" for name, _ in headers):
                    headers.insert(0, ("Content-Type", route.content_type))
                if route.resource.parts or route.resource.cut or route.resource.hold_ms:
                    self._send_parts(route, headers, method == "HEAD")
                    return
                self._send(route.resource.status, headers, route.body, method == "HEAD")

            def _send_parts(
                self, route: Route, headers: Sequence[tuple[str, str]], head: bool
            ) -> None:
                """Sends the body of a resource with `parts` in steps: the text,
                then each part after its delay. With `cut` the length promises
                100 bytes more and the connection closes after the last part. With
                `hold_ms` there is no length, and the connection stays open after the
                last part until the client closes or the time has passed."""
                parts = [server.substitute(text).encode() for _, text in route.resource.parts]
                length = len(route.body) + sum(len(part) for part in parts)
                self.send_response(route.resource.status)
                for name, value in headers:
                    self.send_header(name, value)
                hold = route.resource.hold_ms
                if not hold:
                    self.send_header(
                        "Content-Length", str(length + (100 if route.resource.cut else 0))
                    )
                if route.resource.cut or hold:
                    self.send_header("Connection", "close")
                self.end_headers()
                if head:
                    return
                self.wfile.write(route.body)
                self.wfile.flush()
                for (delay, _), part in zip(route.resource.parts, parts, strict=True):
                    time.sleep(delay / 1000)
                    self.wfile.write(part)
                    self.wfile.flush()
                if hold:
                    server._hold(self.connection, hold / 1000)
                if route.resource.cut or hold:
                    self.close_connection = True

            def _socket(self, route: Route, entry: dict[str, Any] | None) -> None:
                """Answers a WebSocket handshake with a `Session` on this
                thread, which keeps the connection to the end."""
                self.close_connection = True
                _path, _, query = self.path.partition("?")
                session = Session(
                    self.connection, route.resource.socket, entry, server._lock, server._stop
                )
                key = id(session)
                with server._lock:
                    server._sessions[key] = (threading.current_thread(), self.connection)
                try:
                    session.run(self.command, self.headers, query)
                finally:
                    with server._lock:
                        server._sessions.pop(key, None)

            do_GET = do_HEAD = do_POST = do_PUT = do_DELETE = do_PATCH = do_OPTIONS = _serve

            def guess_type(self, path: Any) -> str:
                return mimetypes.guess_type(str(path))[0] or "application/octet-stream"

            def end_headers(self) -> None:
                self.send_header("Cache-Control", "no-store")
                super().end_headers()

            def log_message(self, format: str, *args: Any) -> None:
                log.debug("case server: " + format, *args)

        return ThreadingHTTPServer(("127.0.0.1", 0), Handler)

    def _log(
        self, folder: str, which: str, handler: SimpleHTTPRequestHandler, path: str, body: bytes
    ) -> dict[str, Any]:
        """Logs a request and returns its entry (the server may add fields
        to it after the answer)."""
        headers = handler.headers
        kept = {
            name.lower(): value
            for name, value in sorted(headers.items(), key=lambda item: item[0].lower())
            if name.lower() in _LOGGED_HEADERS
            or name.lower().startswith(("x-", "access-control-request-"))
        }
        entry = {
            "method": handler.command,
            "path": path.removeprefix(f"/{folder}/"),
            "server": which,
            "origin": headers.get("Origin"),
            "cookie": headers.get("Cookie"),
            "headers": kept,
            "body": body.decode("latin-1")[:200] if body else None,
        }
        with self._lock:
            self.requests.setdefault(folder, []).append(entry)
        return entry

    def _answer_for(self, path: str, route: Route, entry: dict[str, Any] | None) -> Route:
        """The answer of a resource with `answers` for this request: the
        first request gets the first, the last answer repeats. The log entry
        gets its index as `answer`."""
        with self._lock:
            index = min(self.counts.get(path, 0), len(route.answers) - 1)
            self.counts[path] = self.counts.get(path, 0) + 1
            if entry is not None:
                entry["answer"] = index
        return route.answers[index]

    def _hold(self, connection: socket.socket, seconds: float) -> None:
        """Keeps a connection open until the client closes it, `seconds`
        have passed or the server closes. `close` joins the thread."""
        key = id(connection)
        with self._lock:
            self._holds[key] = threading.current_thread()
        try:
            self._hold_open(connection, seconds)
        finally:
            with self._lock:
                self._holds.pop(key, None)

    def _hold_open(self, connection: socket.socket, seconds: float) -> None:
        end = time.monotonic() + seconds
        while not self._stop.is_set() and time.monotonic() < end:
            try:
                ready, _, _ = select.select([connection], [], [], 0.05)
                if ready and connection.recv(1, socket.MSG_PEEK) == b"":
                    return
                if ready:
                    # Data that the client sent (nothing is expected): drop it.
                    connection.recv(4096)
            except OSError:
                return

    @staticmethod
    def _options_answer(resource: Resource, request: Any) -> tuple[int, list[tuple[str, str]]]:
        """The status and headers of the answer to an `OPTIONS` request."""
        options = resource.options
        if options == "none":
            return 404, []
        if options == "deny":
            return 200, []
        if options == "permissive" or "status" not in options:
            options = options if isinstance(options, dict) else {}
            origin = request.get("Origin") or "*"
            answer = [
                ("Access-Control-Allow-Origin", origin),
                ("Access-Control-Allow-Credentials", "true"),
                ("Vary", "Origin"),
            ]
            for asked, header in (
                ("Access-Control-Request-Method", "Access-Control-Allow-Methods"),
                ("Access-Control-Request-Headers", "Access-Control-Allow-Headers"),
            ):
                if request.get(asked):
                    answer.append((header, request.get(asked)))
            if "max_age" in options:
                answer.append(("Access-Control-Max-Age", str(options["max_age"])))
            return options.get("status", 204), answer
        answer = list(options.get("headers", ()))
        if "max_age" in options:
            answer.append(("Access-Control-Max-Age", str(options["max_age"])))
        return options["status"], answer

    @property
    def origin(self) -> str:
        """`http://127.0.0.1:PORT`, the origin of the page."""
        return f"http://127.0.0.1:{self._httpds[0].server_address[1]}"

    @property
    def other_origin(self) -> str:
        """The second origin: `http://127.0.0.1:PORT2`."""
        return f"http://127.0.0.1:{self._httpds[1].server_address[1]}"

    @property
    def localhost_origin(self) -> str:
        """`http://localhost:PORT`: the page's server under the host name `localhost`
        (M24 step 1a; another host for the zoom of a site, the same port as `origin`)."""
        return f"http://localhost:{self._httpds[0].server_address[1]}"

    @property
    def localhost_other_origin(self) -> str:
        """`http://localhost:PORT2`: the second server under `localhost`."""
        return f"http://localhost:{self._httpds[1].server_address[1]}"

    def substitute(self, text: str, folder: str = "") -> str:
        """Replaces `$ORIGIN`, `$OTHER`, `$LOCALHOST`, `$LOCALHOST_OTHER` and `$FOLDER` (the
        name of the case folder, `case-N`) in a text."""
        return (
            text.replace("$LOCALHOST_OTHER", self.localhost_other_origin)
            .replace("$LOCALHOST", self.localhost_origin)
            .replace("$ORIGIN", self.origin)
            .replace("$OTHER", self.other_origin)
            .replace("$FOLDER", folder)
        )

    def close(self) -> None:
        self._stop.set()
        with self._lock:
            sessions = list(self._sessions.values())
            holds = list(self._holds.values())
        for _thread, connection in sessions:
            with contextlib.suppress(OSError):
                connection.shutdown(socket.SHUT_RDWR)
        for thread, _connection in sessions:
            thread.join(2)
        for thread in holds:
            thread.join(2)
        for live in self.live.values():
            live.stop()
        for httpd in self._httpds:
            httpd.shutdown()
            httpd.server_close()


def _live_fields(connection: Connection) -> dict[str, Any]:
    """What a live request's log entry shows: `status`, `sent` (the body bytes
    sent so far), `sends`, `late` (the sends that the client did not take on time),
    `blocked_s` (how long the send in progress has waited: a client that does not
    read; 0 between sends), `closed_by` (empty while the stream runs), `seconds`
    (from the request to its end, or to now while it runs) and `at_ms` (the wall
    clock time of the request in ms since 1970, to place it on the page's clock)."""
    now = time.monotonic()
    end = connection.ended if connection.ended is not None else now
    since = connection.sending_since
    return {
        "status": 200,
        "sent": connection.sent[-1][1] if connection.sent else 0,
        "sends": len(connection.sent),
        "late": connection.late[:20],
        "blocked_s": round(now - since, 2) if since is not None else 0.0,
        "closed_by": connection.closed_by,
        "seconds": round(end - connection.opened, 2),
        "at_ms": round(connection.opened_wall * 1000),
    }


HOSTILE_HOLD_S = 60.0
"""How long a hostile answer (`serve`: `stall`, `endless`, `endless-skip`)
holds its connection or sends its filler at most."""

_JAVASCRIPT_TYPE = "text/javascript"
_LINK_ABOVE = 8 << 20
"""Case files above this size (bytes) are linked into the case folder, not
copied."""


def _range_of(header: str | None, size: int) -> tuple[int, int] | str | None:
    """The byte range of a `Range` header for a file of `size` bytes
    (RFC 9110 section 14): `(first, last)`; `None` if it cannot be satisfied;
    `"full"` if there is no header or it is not a single `bytes` range (a
    server ignores such a header)."""
    if not header or not header.startswith("bytes=") or "," in header:
        return "full"
    first, _, last = header.removeprefix("bytes=").strip().partition("-")
    try:
        if first == "":
            count = int(last)
            if count <= 0 or size == 0:
                return None
            return max(0, size - count), size - 1
        start = int(first)
        end = int(last) if last else size - 1
    except ValueError:
        return "full"
    if last and end < start:
        # An invalid range-spec (section 14.1.1): the header is ignored.
        return "full"
    if start >= size:
        return None
    return start, min(end, size - 1)


def _resource_type(resource: Resource) -> str:
    """The `Content-Type` of a resource: its own, else from the extension."""
    if resource.content_type:
        return resource.content_type
    if resource.name.endswith((".js", ".mjs")):
        return _JAVASCRIPT_TYPE
    return mimetypes.guess_type(resource.name)[0] or "text/plain"


def _substituted_socket(resource: Resource, server: CaseServer, folder: str) -> Any:
    """The socket spec of a resource with `$ORIGIN` and the others replaced in
    its headers (a `Location` of a redirect)."""
    spec = resource.socket
    if spec is None:
        return None
    headers = tuple((n, server.substitute(v, folder)) for n, v in spec.headers)
    return replace(spec, headers=headers)


def _answer_route(answer: Resource, server: CaseServer, folder: str, parent: Resource) -> Route:
    """The route of one answer of a resource, with the placeholders replaced."""
    text = server.substitute(answer.text, folder)
    headers = tuple((n, server.substitute(v, folder)) for n, v in answer.headers)
    parts = tuple((delay, server.substitute(part, folder)) for delay, part in answer.parts)
    done = replace(answer, text=text, headers=headers, parts=parts, name=parent.name)
    return Route(done, text.encode("utf-8"), _resource_type(done))


def write_case_files(case: Case, directory: Path) -> None:
    """Copies the `files` of a case into `directory`."""
    for name, source in case.files:
        target = directory / name
        try:
            if source.stat().st_size > _LINK_ABOVE:
                # A real media file can be 160 MB: link it, do not copy it.
                target.unlink(missing_ok=True)
                target.symlink_to(source.resolve())
            else:
                shutil.copyfile(source, target)
        except OSError as error:
            raise ProbeError(f"case {case.name!r}: cannot copy {source}: {error}") from error


def serve_case(case: Case, number: int, directory: Path, server: CaseServer) -> tuple[Path, str]:
    """Writes the page and the resources of a case into its own directory
    below the server's and returns the page's path and URL."""
    folder = f"case-{number}"
    case_dir = directory / folder
    case_dir.mkdir(exist_ok=True)
    write_case_files(case, case_dir)
    if case.http:
        server.media_folders.add(folder)
    server.ranges[folder] = case.ranges
    if case.serve is not None:
        server.serve[folder] = case.serve
    server.answered.pop(folder, None)
    for route in case.live:
        try:
            recording = file_recording(
                route.file,
                route.burst_s,
                route.bit_rate,
                route.content_type,
                form=route.form,
                length=route.length,
                accept_ranges=route.accept_ranges,
            )
        except RecordError as error:
            raise ProbeError(f"case {case.name!r}: live route {route.name!r}: {error}") from error
        path = f"/{folder}/{route.name}"
        if path in server.live:
            server.live[path].stop()
        server.live[path] = LiveServer(recording, route.plan, listen=False)
    for resource in case.resources:
        text = server.substitute(resource.text, folder)
        (case_dir / resource.name).write_text(text, encoding="utf-8")
        headers = tuple((n, server.substitute(v, folder)) for n, v in resource.headers)
        options = resource.options
        if isinstance(options, dict) and "headers" in options:
            options = {
                **options,
                "headers": tuple((n, server.substitute(v, folder)) for n, v in options["headers"]),
            }
        replaced = replace(
            resource,
            text=text,
            headers=headers,
            options=options,
            answers=(),
            socket=_substituted_socket(resource, server, folder),
        )
        answers = tuple(
            _answer_route(answer, server, folder, resource) for answer in resource.answers
        )
        path = f"/{folder}/{resource.name}"
        server.routes[path] = Route(
            replaced, text.encode("utf-8"), _resource_type(resource), answers
        )
        server.counts.pop(path, None)
    page_path = case_dir / f"case-{number}.html"
    page_path.write_text(server.substitute(case.html, folder), encoding="utf-8")
    return page_path, f"{server.origin}/{folder}/{page_path.name}"
