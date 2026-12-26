"""Live HTTP streams: record one, serve the recording as a live server (M16 step 1a,
docs/testing.md "Live streams").

A live audio stream (an Icecast or Shoutcast station, `https://strm112.1.fm/...`)
answers `HTTP/1.0 200` without `Content-Length`, ignores `Range`, sends a burst of
the last seconds of audio at once, and then the bit rate until the client goes away.
`record_stream` records the response head, the body and the arrival time of each read
(`timeline`), into a directory that is never committed (`fixtures/js/onefm-live/`).
`LiveServer` serves such a recording as the server did: the recorded head, the burst
and the recorded timeline, then the end by close. `Plan` changes the delivery: no
burst, a link of a given speed, network pauses, a loop.

The schedule (`schedule`) is a plain generator without sockets, so the tests need no
network and the probe tool's server can call `LiveServer` or `schedule` later.

M16 step 3b2: `file_recording` takes the shape of the response head (`form_head`, `FORMS`):
the Shoutcast status line `ICY 200 OK`, Icecast 2's headers, `Transfer-Encoding: chunked`
(`chunk_frame`), a close-delimited HTTP/1.1 body; a content type that is wrong or missing, a
`Content-Length` that the stream does not reach, a claim of `Accept-Ranges: bytes`.
"""

import contextlib
import dataclasses
import itertools
import json
import math
import select
import socket
import socketserver
import ssl
import struct
import subprocess
import threading
import time
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

HEAD_FILE = "head.json"
BODY_FILE = "body.bin"
TIMELINE_FILE = "timeline.json"

USER_AGENT = "Mozilla/5.0 (X11; Linux x86_64) swb"
"""The `User-Agent` of the recorder (a station may answer by agent; swb's own differs
only in its version)."""

READ_SIZE = 65536
"""The size of one `recv` of the recorder: a read returns what is there, so the sizes
are those of the TLS records and TCP segments, as for a client that reads 64 KiB."""

CHUNK = 16384
"""The size of the chunks of a stream without the recorded burst (the 1.fm server
sends 16 KiB every 0.5 s)."""


LATE_S = 0.05
"""A send that ends this much after its due time counts as late (`Connection.late`)."""


class RecordError(RuntimeError):
    """The recorder cannot record (a bad URL, a failed connect, an unsupported head)."""


@dataclass(frozen=True)
class Recording:
    """A recorded live response."""

    directory: Path
    url: str
    request: str
    """The request that was sent (text, for the notes)."""
    status_line: str
    """For example `HTTP/1.0 200 OK`."""
    headers: list[tuple[str, str]]
    timeline: list[tuple[float, int]]
    """`(seconds since the response head, bytes of the body received so far)` per read."""
    body_file: Path | None = None
    """The body file of a stream made from a plain file (`file_recording`); else the
    recording's `body.bin`."""
    steady: float = 0.0
    """The steady rate in bytes per second of a stream made from a file (0: measure it
    from the timeline)."""
    chunk: int = 0
    """The size of the sends of a stream made from a file (0: `CHUNK`)."""
    chunked: bool = False
    """The body is sent in `Transfer-Encoding: chunked` framing, one chunk per send (the
    head names the encoding; the end of the body is the chunk of size 0)."""
    line_end: str = "\r\n"
    """The end of each line of the head (`\\n` only in the `icy-lf` form)."""
    colon: str = ": "
    """What stands between a header's name and value (Shoutcast v1: `:` without a space)."""

    @property
    def body(self) -> Path:
        """The body file."""
        return self.body_file or self.directory / BODY_FILE

    @property
    def size(self) -> int:
        """The bytes of the body."""
        return self.timeline[-1][1] if self.timeline else 0

    @property
    def seconds(self) -> float:
        """The time of the last read."""
        return self.timeline[-1][0] if self.timeline else 0.0

    def head_bytes(self) -> bytes:
        """The response head as it was received (status line, headers, empty line)."""
        lines = [
            self.status_line,
            *(f"{name}{self.colon}{value}" for name, value in self.headers),
            "",
            "",
        ]
        return self.line_end.join(lines).encode("latin-1")


def steady_rate(timeline: list[tuple[float, int]]) -> float:
    """The bytes per second of the second half of the timeline (after the burst).
    0.0 when the timeline is too short."""
    if len(timeline) < 2:
        return 0.0
    end_t, end_bytes = timeline[-1]
    half = end_t / 2
    start = next(((t, b) for t, b in timeline if t >= half), None)
    if start is None or end_t - start[0] <= 0:
        return 0.0
    return (end_bytes - start[1]) / (end_t - start[0])


# ----- Recording -----


def _parse_head(raw: bytes) -> tuple[str, list[tuple[str, str]]]:
    text = raw.decode("latin-1")
    lines = text.split("\r\n")
    status_line, rest = lines[0], lines[1:]
    headers = []
    for line in rest:
        if not line:
            continue
        name, sep, value = line.partition(":")
        if not sep:
            raise RecordError(f"bad header line {line!r}")
        headers.append((name.strip(), value.strip()))
    return status_line, headers


def request_text(url: str, user_agent: str = USER_AGENT) -> str:
    """The request of the recorder: `GET` with `Range: bytes=0-` and `Accept-Encoding:
    identity`, as swb's media requests."""
    parts = urlsplit(url)
    path = parts.path or "/"
    if parts.query:
        path += "?" + parts.query
    return (
        f"GET {path} HTTP/1.1\r\nHost: {parts.netloc}\r\nUser-Agent: {user_agent}\r\n"
        "Accept: */*\r\nRange: bytes=0-\r\nAccept-Encoding: identity\r\n"
        "Connection: close\r\n\r\n"
    )


def record_stream(
    url: str,
    seconds: float,
    directory: Path,
    clock: Callable[[], float] = time.monotonic,
) -> Recording:
    """Records `seconds` of a live HTTP(S) stream into `directory` (created): the
    head, the body and the timeline. The clock starts when the head is complete.
    Raises `RecordError`; a body that ends early (the server closes) is recorded as
    far as it came."""
    parts = urlsplit(url)
    if parts.scheme not in ("http", "https") or not parts.hostname:
        raise RecordError(f"not an http(s) URL: {url!r}")
    port = parts.port or (443 if parts.scheme == "https" else 80)
    request = request_text(url)
    directory.mkdir(parents=True, exist_ok=True)
    try:
        raw = socket.create_connection((parts.hostname, port), timeout=15)
    except OSError as error:
        raise RecordError(f"connect to {parts.hostname}:{port}: {error}") from error
    sock: socket.socket = raw
    if parts.scheme == "https":
        sock = ssl.create_default_context().wrap_socket(raw, server_hostname=parts.hostname)
    timeline: list[tuple[float, int]] = []
    with contextlib.closing(sock), (directory / BODY_FILE).open("wb") as body:
        sock.sendall(request.encode("latin-1"))
        head, rest = _read_head(sock)
        t0 = clock()
        status_line, headers = _parse_head(head)
        status = status_line.split(" ", 2)
        if len(status) < 2 or status[1] not in ("200", "206"):
            raise RecordError(f"not a stream: {status_line!r}")
        if any(n.lower() == "transfer-encoding" and "chunked" in v for n, v in headers):
            raise RecordError("a chunked response is not supported by the recorder")
        total = 0
        if rest:
            body.write(rest)
            total = len(rest)
            timeline.append((0.0, total))
        sock.settimeout(1.0)
        while clock() - t0 < seconds:
            try:
                data = sock.recv(READ_SIZE)
            except TimeoutError:
                continue
            except OSError:
                break
            if not data:
                break
            body.write(data)
            total += len(data)
            timeline.append((round(clock() - t0, 4), total))
    recording = Recording(directory, url, request, status_line, headers, timeline)
    save_recording(recording)
    return recording


def _read_head(sock: socket.socket) -> tuple[bytes, bytes]:
    """Reads up to the empty line of the response head. Returns the head (with its
    final CRLF CRLF) and the body bytes that came with it."""
    sock.settimeout(30.0)
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = sock.recv(READ_SIZE)
        if not chunk:
            raise RecordError("the connection closed before the end of the head")
        data += chunk
        if len(data) > 65536:
            raise RecordError("the response head is longer than 64 KiB")
    end = data.index(b"\r\n\r\n") + 4
    return data[:end], data[end:]


def save_recording(recording: Recording) -> None:
    """Writes `head.json` and `timeline.json` next to the body file."""
    head = {
        "url": recording.url,
        "request": recording.request,
        "status_line": recording.status_line,
        "headers": recording.headers,
    }
    (recording.directory / HEAD_FILE).write_text(json.dumps(head, indent=2), encoding="utf-8")
    (recording.directory / TIMELINE_FILE).write_text(
        json.dumps(recording.timeline), encoding="utf-8"
    )


def load_recording(directory: Path) -> Recording:
    """Reads a recording. Raises `RecordError` for a directory that is not one."""
    try:
        head = json.loads((directory / HEAD_FILE).read_text(encoding="utf-8"))
        timeline = json.loads((directory / TIMELINE_FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise RecordError(f"{directory}: not a recording ({error})") from error
    return Recording(
        directory,
        head["url"],
        head["request"],
        head["status_line"],
        [(n, v) for n, v in head["headers"]],
        [(float(t), int(b)) for t, b in timeline],
    )


BURST_RATE = 1_400_000
"""The speed of the burst of a stream made from a file, bytes per second (the 1.fm
server sent its burst at about 1.4 MB/s)."""

FILE_TYPES = {".mp3": "audio/mpeg", ".aac": "audio/aac"}
"""The `Content-Type` of the plain files that a station would send."""


def audio_seconds(path: Path) -> float:
    """The length of the audio of a file in seconds: the sum of the packet durations
    from `ffprobe` (a bare ADTS file has no duration in its header). Raises
    `RecordError` when `ffprobe` fails."""
    command = [
        "ffprobe", "-v", "error", "-select_streams", "a:0",
        "-show_entries", "packet=duration_time", "-of", "csv=p=0", str(path),
    ]  # fmt: skip
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=120, check=False)
        seconds = sum(float(line.strip(",")) for line in done.stdout.split() if line.strip(","))
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        raise RecordError(f"{path}: cannot measure the audio with ffprobe ({error})") from error
    if seconds <= 0:
        raise RecordError(f"{path}: no audio packets")
    return seconds


def has_audio_stream(path: Path) -> bool | None:
    """Whether `path` has an audio stream, by `ffprobe`; None if `ffprobe` is missing or
    cannot read the file."""
    command = [
        "ffprobe", "-v", "error", "-select_streams", "a",
        "-show_entries", "stream=index", "-of", "csv=p=0", str(path),
    ]  # fmt: skip
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=30, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return bool(done.stdout.strip()) if done.returncode == 0 else None


def file_recording(
    path: Path,
    burst_s: float = 20.0,
    bit_rate: float | None = None,
    content_type: str | None = None,
    chunk: int | None = None,
    burst_rate: float = BURST_RATE,
    form: str = "http10",
    length: int | str | None = None,
    accept_ranges: str | None = None,
) -> Recording:
    """A live stream from a plain audio file, as a station sends it: `HTTP/1.0 200`
    without `Content-Length`, a burst of `burst_s` seconds of audio at `burst_rate`
    bytes a second, then the bit rate in sends of `chunk` bytes (default half a second
    of audio, as the 1.fm server's 16 KiB at 256 kbit/s). `bit_rate` is in bytes per
    second; by default the file's size over its audio seconds (`audio_seconds`). The
    timeline is computed from the file, not recorded. `form` is the shape of the head
    (`form_head`); `content_type` `""` sends no `Content-Type`; `length` is a
    `Content-Length` to send (a number, or `"real"` for the file's size: a lie when it
    is larger than the stream's end); `accept_ranges` a claim of ranges. Raises
    `RecordError` for an unreadable or empty file or an unknown form."""
    try:
        size = path.stat().st_size
    except OSError as error:
        raise RecordError(f"{path}: {error.strerror or error}") from error
    if size == 0:
        raise RecordError(f"{path}: empty")
    steady = bit_rate or size / audio_seconds(path)
    send = chunk or max(1024, int(steady / 2))
    burst_bytes = min(size, int(burst_s * steady)) if burst_s > 0 else 0
    timeline: list[tuple[float, int]] = []
    sent = 0
    while sent < burst_bytes:
        sent = min(burst_bytes, sent + send)
        timeline.append((round(sent / burst_rate, 4), sent))
    start = timeline[-1][0] if timeline else 0.0
    while sent < size:
        sent = min(size, sent + send)
        timeline.append((round(start + (sent - burst_bytes) / steady, 4), sent))
    if content_type is None:
        content_type = FILE_TYPES.get(path.suffix.lower(), "application/octet-stream")
    declared = size if length == "real" else length
    status_line, headers, chunked, line_end, colon = form_head(
        form, content_type, steady, declared, accept_ranges
    )
    return Recording(
        path.parent,
        f"file://{path}",
        "GET /stream HTTP/1.1",
        status_line,
        headers,
        timeline,
        body_file=path,
        steady=steady,
        chunk=send,
        chunked=chunked,
        line_end=line_end,
        colon=colon,
    )


FORMS = ("http10", "icy", "icy-lf", "icecast2", "chunked", "close11")
"""The forms of the response head (`form_head`)."""

_EXPIRED = "Mon, 26 Jul 1997 05:00:00 GMT"


def _icy_headers(steady: float) -> list[tuple[str, str]]:
    """The `icy-*` headers that Shoutcast and Icecast send (the values are made up)."""
    return [
        ("icy-name", "swb test stream"),
        ("icy-genre", "Test"),
        ("icy-url", "http://127.0.0.1/"),
        ("icy-pub", "0"),
        ("icy-br", str(round(steady * 8 / 1000))),
    ]


def form_head(
    form: str,
    content_type: str,
    steady: float,
    length: int | None = None,
    accept_ranges: str | None = None,
) -> tuple[str, list[tuple[str, str]], bool, str, str]:
    """The head of a response in one of the `FORMS`: `(status line, headers, chunked, the
    line end, the colon)`. `content_type` `""` sends none; `length` sends a
    `Content-Length`; `accept_ranges` sends `Accept-Ranges` (the default of the form).

    - `http10`: `HTTP/1.0 200 OK`, `Cache-Control: no-cache`, `Accept-Ranges: none`,
      `Connection: close` (the 1.fm station).
    - `icy`: Shoutcast v1: `ICY 200 OK`, lower-case header names, no space after the colon
      (`icy-notice1`, `icy-notice2`, `icy-name`, `icy-genre`, `icy-url`, `icy-pub`,
      `icy-br`), no `Connection` and no `Accept-Ranges`. `icy-lf` is the same with lines
      that end in `\\n` only: a variant to test the reader's tolerance (not a form that a
      server is known to send).
    - `icecast2`: Icecast 2.4: `HTTP/1.0 200 OK`, `icy-*`, `Server: Icecast 2.4.4`,
      `Cache-Control: no-cache, no-store`, `Pragma: no-cache`, an `Expires` in the past,
      `Access-Control-Allow-Origin: *`.
    - `chunked`: `HTTP/1.1 200 OK` with `Transfer-Encoding: chunked` (a CDN, Icecast 2.5).
    - `close11`: `HTTP/1.1 200 OK` without a length, `Connection: close`.
    """
    if form not in FORMS:
        raise RecordError(f"unknown form {form!r} (known: {', '.join(FORMS)})")
    kind = [("Content-Type", content_type)] if content_type else []
    size = [("Content-Length", str(length))] if length is not None else []
    ranges = [("Accept-Ranges", accept_ranges)] if accept_ranges else []
    if form in ("icy", "icy-lf"):
        notice = [
            ("icy-notice1", '<BR>This stream requires <a href="http://www.winamp.com/">Winamp</a><BR>'),
            ("icy-notice2", "SHOUTcast Distributed Network Audio Server/Linux v1.9.2<BR>"),
        ]  # fmt: skip
        kind = [("content-type", content_type)] if content_type else []
        headers = [*notice, *_icy_headers(steady), *kind, *size, *ranges]
        return "ICY 200 OK", headers, False, "\n" if form == "icy-lf" else "\r\n", ":"
    if form == "icecast2":
        headers = [
            *kind,
            *_icy_headers(steady),
            ("Server", "Icecast 2.4.4"),
            ("Cache-Control", "no-cache, no-store"),
            ("Pragma", "no-cache"),
            ("Expires", _EXPIRED),
            ("Access-Control-Allow-Origin", "*"),
            *size,
            *ranges,
        ]
        return "HTTP/1.0 200 OK", headers, False, "\r\n", ": "
    if form == "chunked":
        headers = [
            *kind,
            ("Cache-Control", "no-cache"),
            ("Transfer-Encoding", "chunked"),
            *size,
            *ranges,
        ]
        return "HTTP/1.1 200 OK", headers, True, "\r\n", ": "
    status = "HTTP/1.0 200 OK" if form == "http10" else "HTTP/1.1 200 OK"
    headers = [
        *kind,
        ("Cache-Control", "no-cache"),
        *size,
        ("Accept-Ranges", accept_ranges or "none"),
        ("Connection", "close"),
    ]
    return status, headers, False, "\r\n", ": "


def load_stream(path: Path, burst_s: float = 20.0) -> Recording:
    """The stream that `path` names for a tool: a recording directory of `live-record`,
    or a plain audio file (`file_recording` with `burst_s`)."""
    return load_recording(path) if path.is_dir() else file_recording(path, burst_s)


def describe(recording: Recording) -> dict[str, Any]:
    """The facts of a recording: the head, the sizes, the burst from the timeline
    and (with `ffprobe`) the codec, the sample rate, the channels, the bit rate and
    the packet count."""
    rate = steady_rate(recording.timeline)
    facts: dict[str, Any] = {
        "url": recording.url,
        "status_line": recording.status_line,
        "headers": recording.headers,
        "bytes": recording.size,
        "seconds": recording.seconds,
        "reads": len(recording.timeline),
        "steady_bytes_per_s": round(rate, 1),
    }
    facts["received_by"] = {
        f"{at:g}s": next((b for t, b in reversed(recording.timeline) if t <= at), 0)
        for at in (0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0, 10.0)
    }
    facts.update(burst(recording.timeline, rate))
    facts["gaps_over_1s"] = [
        (round(a[0], 3), round(b[0] - a[0], 3))
        for a, b in itertools.pairwise(recording.timeline)
        if b[0] - a[0] > 1.0
    ]
    facts["ffprobe"] = ffprobe(recording.body)
    return facts


def burst(timeline: list[tuple[float, int]], rate: float) -> dict[str, Any]:
    """The burst of a timeline: the bytes that came before the first quiet interval
    (0.2 s without a read) after the first read, and the seconds of audio that these
    are at the steady rate."""
    if len(timeline) < 2 or rate <= 0:
        return {}
    end = timeline[-1]
    for (t_a, b_a), (t_b, _) in itertools.pairwise(timeline):
        if t_b - t_a >= 0.2:
            end = (t_a, b_a)
            break
    return {
        "burst_bytes": end[1],
        "burst_seconds_of_audio": round(end[1] / rate, 2),
        "burst_arrival_s": round(end[0], 3),
    }


def ffprobe(path: Path) -> dict[str, Any]:
    """The first audio stream's facts and the packet count from `ffprobe` (an empty
    dict when it is not installed or fails)."""
    command = [
        "ffprobe", "-v", "error", "-count_packets", "-show_streams", "-show_format",
        "-of", "json", str(path),
    ]  # fmt: skip
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=120, check=False)
        data = json.loads(done.stdout)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return {}
    streams = [s for s in data.get("streams", []) if s.get("codec_type") == "audio"]
    if not streams:
        return {}
    s = streams[0]
    fmt = data.get("format", {})
    keys = (
        "codec_name", "sample_rate", "channels", "channel_layout", "bit_rate", "nb_read_packets",
    )  # fmt: skip
    out = {k: s.get(k) for k in keys}
    out["format_name"] = fmt.get("format_name")
    out["format_bit_rate"] = fmt.get("bit_rate")
    out["start_time"] = s.get("start_time")
    out["duration"] = s.get("duration")
    return out


# ----- The schedule -----


@dataclass(frozen=True)
class Plan:
    """How a recording is delivered."""

    burst: bool = True
    """False: the bit rate from the start (`initial_s` of audio at once, then `CHUNK`
    bytes at the steady rate) instead of the recorded timeline."""
    initial_s: float = 0.0
    """Without the burst: the seconds of audio sent at time 0."""
    rate: float = 1.0
    """The link speed: every time of the recorded or generated timeline is divided by
    it (0.5: half the speed, the burst takes twice as long)."""
    pauses: tuple[tuple[float, float], ...] = ()
    """`(at, seconds)`: from output time `at` nothing is sent for `seconds`."""
    catch_up: bool = False
    """A pause delays the data that was due in it and sends it at its end at once,
    and the later data keeps its time (a network that stalls); else every later time
    moves by the pause (a source that stalls)."""
    loop: bool = False
    """When the body ends, send it again from its first frame at the steady rate."""
    chunk: int | None = None
    """The size of the sends without the recorded timeline; None: the recording's
    (a stream made from a file) or `CHUNK`."""
    steady: float | None = None
    """The steady rate in bytes per second; None: the recording's (a stream made from a
    file) or measured from the timeline."""
    close_at: float | None = None
    """Stop sending at this output time and close the connection (a station that ends
    the stream, or a lost connection with `reset`); None: at the end of the body."""
    reset: bool = False
    """The close at `close_at` is a TCP reset (a lost connection), not an orderly
    close."""
    silent: bool = False
    """Send the head and then no byte at all (a server that accepts the request and
    never answers with data); the connection stays open until `close_at` or the
    client goes away."""


def chunk_size(rec: Recording, plan: Plan) -> int:
    """The size of the sends that a plan makes without the recorded timeline."""
    return plan.chunk or rec.chunk or CHUNK


def _base_events(rec: Recording, plan: Plan, steady: float) -> Iterator[tuple[float, int]]:
    """The `(time, end offset)` events of the first pass over the body."""
    if plan.burst:
        yield from rec.timeline
        return
    chunk = chunk_size(rec, plan)
    initial = max(int(plan.initial_s * steady), chunk)  # at least one chunk at time 0
    size = rec.size
    end = min(size, initial)
    if end > 0:
        yield 0.0, end
    while end < size:
        end = min(size, end + chunk)
        yield (end - initial) / steady, end


def _body_events(rec: Recording, plan: Plan, steady: float) -> Iterator[tuple[float, int]]:
    """`(time, end offset)` for the whole stream: the first pass, then (with `loop`)
    later passes at the steady rate, the offsets counting on."""
    last_t, last_end = 0.0, 0
    for t, end in _base_events(rec, plan, steady):
        yield t, end
        last_t, last_end = t, end
    if not plan.loop or rec.size == 0 or steady <= 0:
        return
    size = rec.size
    offset = last_end
    chunk = chunk_size(rec, plan)
    while True:
        end = 0
        while end < size:
            end = min(size, end + chunk)
            yield last_t + (offset + end - last_end) / steady, offset + end
        offset += size


def apply_pauses(t: float, pauses: tuple[tuple[float, float], ...], catch_up: bool) -> float:
    """The time of an event after the pauses (sorted by `at`)."""
    for at, length in sorted(pauses):
        if t < at:
            continue
        if catch_up:
            if t < at + length:
                t = at + length
        else:
            t += length
    return t


def schedule(rec: Recording, plan: Plan | None = None) -> Iterator[tuple[float, int, int]]:
    """The deliveries of a plan: `(due seconds since the head, start offset, end
    offset)` in the order of the body. Infinite with `loop`. Offsets count across
    the loops; `body_slice` maps them to bytes."""
    plan = plan or Plan()
    if plan.rate <= 0:
        raise RecordError(f"the link speed must be above 0, not {plan.rate}")
    if plan.silent:
        return
    steady = plan.steady
    if steady is None:
        steady = rec.steady or steady_rate(rec.timeline)
    if steady <= 0 and (not plan.burst or plan.loop):
        raise RecordError("the recording is too short to know its steady rate")
    start = 0
    last_due = 0.0
    for t, end in _body_events(rec, plan, steady):
        if end <= start:
            continue
        due = apply_pauses(t / plan.rate, plan.pauses, plan.catch_up)
        due = max(due, last_due)  # deliveries never go back in time
        yield due, start, end
        start, last_due = end, due


def body_slice(data: bytes, start: int, end: int) -> bytes:
    """The bytes of the stream offsets `[start, end)`: the body repeated for a loop."""
    size = len(data)
    if size == 0:
        return b""
    out = bytearray()
    position = start
    while position < end:
        index = position % size
        take = min(end - position, size - index)
        out += data[index : index + take]
        position += take
    return bytes(out)


# ----- MP3 frames (for a loop that joins at a frame boundary) -----

_MPEG1_L3_BITRATES = (0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320)
_MPEG1_RATES = (44100, 48000, 32000)


def mp3_frame_length(header: bytes) -> int | None:
    """The length of an MPEG-1 Layer III frame from its 4-byte header, or None when
    it is not a valid one (only the layout that the 1.fm station uses)."""
    if len(header) < 4 or header[0] != 0xFF or (header[1] & 0xFE) != 0xFA:
        return None  # sync, MPEG-1, layer III
    bitrate_index = header[2] >> 4
    rate_index = (header[2] >> 2) & 3
    if bitrate_index in (0, 15) or rate_index == 3:
        return None
    padding = (header[2] >> 1) & 1
    return 144 * _MPEG1_L3_BITRATES[bitrate_index] * 1000 // _MPEG1_RATES[rate_index] + padding


def mp3_trim(data: bytes) -> tuple[int, int]:
    """`(start, end)` of the run of whole MPEG-1 Layer III frames in `data` that
    begins at the first position where three frames follow one another, and ends at
    the last whole frame. `(0, len(data))` when `data` has no such run (not MP3)."""
    first = None
    for i in range(min(len(data), 1 << 16)):
        position, count = i, 0
        while count < 3:
            length = mp3_frame_length(data[position : position + 4])
            if length is None:
                break
            position += length
            count += 1
        if count == 3:
            first = i
            break
    if first is None:
        return 0, len(data)
    position = first
    while True:
        length = mp3_frame_length(data[position : position + 4])
        if length is None or position + length > len(data):
            return first, position
        position += length


def adts_frame_length(header: bytes) -> int | None:
    """The length of an ADTS frame from its header, or None when it is not one."""
    if len(header) < 7 or header[0] != 0xFF or (header[1] & 0xF6) != 0xF0:
        return None
    length = ((header[3] & 3) << 11) | (header[4] << 3) | (header[5] >> 5)
    return length if length >= 7 else None


def frames(data: bytes) -> list[bytes]:
    """The whole frames of an MP3 or ADTS stream, in order. The MP3 run starts where three
    frames follow one another (`mp3_trim`); ADTS starts at byte 0."""
    adts = adts_frame_length(data[:7]) is not None
    start, end = (0, len(data)) if adts else mp3_trim(data)
    out: list[bytes] = []
    position = start
    while position < end:
        window = data[position : position + 7]
        length = adts_frame_length(window) if adts else mp3_frame_length(window)
        if length is None or position + length > end:
            break
        out.append(data[position : position + length])
        position += length
    return out


# ----- The server -----


@dataclass
class Connection:
    """What the server saw and did on one connection (for the measurements)."""

    request: str
    opened: float
    sent: list[tuple[float, int]] = field(default_factory=list)
    """`(seconds since the head, bytes of the body sent so far)` per send."""
    late: list[tuple[float, float]] = field(default_factory=list)
    """`(due time, seconds late)` of the sends that finished more than `LATE_S` after
    their due time: the client did not read and the socket's buffer was full."""
    closed_by: str = ""
    """`end` (the server closed after the last byte or at `Plan.close_at`), `reset`
    (it reset the connection), `client` (a failed send or a close) or `stop`."""
    opened_wall: float = field(default_factory=time.time)
    """The wall clock time of the request (`time.time()`), to place the connection on
    another clock (the page's)."""
    ended: float | None = None
    """The monotonic time at which the answer ended (`respond` returned); None while it
    runs."""
    sending_since: float | None = None
    """The monotonic time at which the send in progress began, or None between sends: a
    send that does not end is a client that does not read (the entry of `late` comes
    when the send ends)."""

    def summary(self, *, sends: bool = False) -> dict[str, Any]:
        """The server's view of the connection for a result file: the first line of the
        request, the body bytes sent, the `late` sends (the first 20), how it ended; with
        `sends` also the number of sends."""
        view: dict[str, Any] = {
            "request": self.request.splitlines()[0] if self.request else "",
            "sent_bytes": self.sent[-1][1] if self.sent else 0,
        }
        if sends:
            view["sends"] = len(self.sent)
        view["late"] = self.late[:20]
        view["closed_by"] = self.closed_by
        return view


class LiveServer:
    """A local HTTP server that serves a recording as a live stream: the recorded
    head (`HTTP/1.0 200`, no `Content-Length`; the answer is the same for every
    request, `Range` included), the deliveries of the plan, then the close.

    Use as a context manager, or call `start` and `stop`. `url` is the address of
    the stream (`http://127.0.0.1:PORT/stream`; the path is not checked)."""

    def __init__(
        self,
        recording: Recording,
        plan: Plan | None = None,
        host: str = "127.0.0.1",
        port: int = 0,
        loop_whole_frames: bool = True,
        listen: bool = True,
    ) -> None:
        self.recording = recording
        self.plan = plan or Plan()
        self.connections: list[Connection] = []
        self._lock = threading.Lock()
        self._stop = threading.Event()
        data = recording.body.read_bytes()
        if self.plan.loop and loop_whole_frames:
            start, end = mp3_trim(data)
            data = data[start:end]
            self.recording = _trimmed(recording, start, end)
        self._data = data
        self._server = _Server((host, port), _Handler, self) if listen else None

    @property
    def port(self) -> int:
        """The port that the server listens on (0 without `listen`)."""
        return int(self._server.server_address[1]) if self._server else 0

    @property
    def data(self) -> bytes:
        """The body that one pass sends (with `loop`, cut to whole MP3 frames)."""
        return self._data

    @property
    def url(self) -> str:
        """The address of the stream."""
        return f"http://127.0.0.1:{self.port}/stream"

    def start(self) -> "LiveServer":
        """Starts serving in a thread (a server without `listen` has nothing to start:
        a caller gives it connections through `respond`)."""
        if self._server is not None:
            threading.Thread(target=self._server.serve_forever, daemon=True).start()
        return self

    def stop(self) -> None:
        """Stops the server and ends the connections."""
        self._stop.set()
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()

    def __enter__(self) -> "LiveServer":
        return self.start()

    def __exit__(self, *_exc: object) -> None:
        self.stop()

    def serve(self, sock: socket.socket) -> None:
        """Answers one connection: reads the request head, sends the head and the
        deliveries on their times, closes."""
        sock.settimeout(10.0)
        try:
            request = _read_request(sock)
        except OSError:
            return
        self.respond(sock, request)

    def respond(
        self, sock: socket.socket, request: str, connection: Connection | None = None
    ) -> Connection:
        """Answers a request that is already read: sends the head and the deliveries
        of the plan on their times, then closes (an orderly close at the end or at
        `Plan.close_at`, a reset with `Plan.reset`; with `Plan.silent` no byte after
        the head). The server notices a client that goes away during a wait. Returns
        the connection's record (`connection`, when the caller made it to read it
        while the answer runs). The probe tool's server calls it with the socket of
        its own request handler."""
        connection = connection or Connection(request, time.monotonic())
        with self._lock:
            self.connections.append(connection)
        try:
            return self._respond(sock, connection)
        finally:
            connection.ended = time.monotonic()

    def _respond(self, sock: socket.socket, connection: Connection) -> Connection:
        """The body of `respond`."""
        with contextlib.suppress(OSError):
            sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        sock.settimeout(None)
        plan = self.plan
        try:
            sock.sendall(self.recording.head_bytes())
            t0 = time.monotonic()
            for due, start, end in schedule(self.recording, plan):
                if plan.close_at is not None and due >= plan.close_at:
                    break
                if why := self._wait_until(sock, t0 + due):
                    connection.closed_by = why
                    return connection
                connection.sending_since = time.monotonic()
                piece = body_slice(self._data, start, end)
                sock.sendall(chunk_frame(piece) if self.recording.chunked else piece)
                connection.sending_since = None
                done = time.monotonic() - t0
                connection.sent.append((round(done, 4), end))
                if done - due > LATE_S:  # the client did not read: the socket's buffer is full
                    connection.late.append((round(due, 3), round(done - due, 3)))
            if plan.close_at is not None or plan.silent:
                until = t0 + plan.close_at if plan.close_at is not None else math.inf
                if why := self._wait_until(sock, until):
                    connection.closed_by = why
                    return connection
            connection.closed_by = "reset" if plan.reset else "end"
            if plan.reset:
                reset(sock)
                return connection
            if self.recording.chunked:
                sock.sendall(LAST_CHUNK)  # a complete body: the server ended the stream
        except OSError:
            connection.closed_by = "client"
            connection.sending_since = None
        with contextlib.suppress(OSError):
            sock.shutdown(socket.SHUT_RDWR)
        return connection

    def _wait_until(self, sock: socket.socket, when: float) -> str:
        """Waits until the monotonic time `when`. Returns `""` when it came, `stop`
        when the server stopped and `client` when the client closed the connection or
        it failed (what the client sends meanwhile is dropped)."""
        while (remaining := when - time.monotonic()) > 0:
            if self._stop.is_set():
                return "stop"
            try:
                ready, _, _ = select.select([sock], [], [], min(remaining, 0.1))
                if ready and not sock.recv(4096):
                    return "client"
            except OSError:
                return "client"
        return ""


LAST_CHUNK = b"0\r\n\r\n"
"""The end of a chunked body."""


def chunk_frame(data: bytes) -> bytes:
    """One chunk of a `Transfer-Encoding: chunked` body (RFC 9112 section 7.1): the size in
    hex, CRLF, the data, CRLF."""
    return b"%x\r\n" % len(data) + data + b"\r\n"


def reset(sock: socket.socket) -> None:
    """Closes the connection with a TCP reset (a linger time of 0): the client sees
    `ECONNRESET`, not the end of the stream."""
    with contextlib.suppress(OSError):
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        sock.close()


def _trimmed(recording: Recording, start: int, end: int) -> Recording:
    """The recording of a body that is cut to `[start, end)`: the timeline's byte
    counts move by `start` and stop at `end`."""
    if (start, end) == (0, recording.size):
        return recording
    timeline = []
    for t, total in recording.timeline:
        kept = min(max(total - start, 0), end - start)
        if not timeline or kept > timeline[-1][1]:
            timeline.append((t, kept))
    return dataclasses.replace(recording, timeline=timeline)


def _read_request(sock: socket.socket) -> str:
    data = b""
    while b"\r\n\r\n" not in data:
        chunk = sock.recv(4096)
        if not chunk:
            raise OSError("closed")
        data += chunk
        if len(data) > 65536:
            raise OSError("request too long")
    return data.decode("latin-1")


class _Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, address: tuple[str, int], handler: type, live: LiveServer) -> None:
        self.live = live
        super().__init__(address, handler)


class _Handler(socketserver.BaseRequestHandler):
    def handle(self) -> None:
        server = self.server
        assert isinstance(server, _Server)
        server.live.serve(self.request)
