"""A WebSocket server for the case server of the probe tool (M27 step 1).

It speaks RFC 6455 (https://www.rfc-editor.org/rfc/rfc6455) on the Python
standard library only: the handshake (section 4), the frames (section 5) and
the close (section 7). A resource of a case with a `socket` key answers a
handshake with a `Session`, which runs the case's script of actions on the
connection (see `probe_cases.SocketSpec` for the keys and the module comment
of `probe_cases.py` for the actions) and logs what the server received.

The Rust version `crates/automation/tests/common/probe_socket.rs` writes the same
`socket` log object for the probe tests of swb: a change of that object needs a change of
both files. `crates/engine/tests/sockets/server.rs` is a third, smaller server for the
network tests of swb.

The session is for measuring a client, so it can also send what a correct
server never sends (`invalid` actions, `raw` bytes, a wrong accept key).
"""

import base64
import binascii
import contextlib
import hashlib
import logging
import socket
import struct
import threading
import time
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from typing import Any

log = logging.getLogger(__name__)

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
"""The GUID of RFC 6455 section 1.3."""
MAX_FRAME = 16 << 20
"""A client frame with a longer payload closes the connection with 1009."""
SESSION_S = 60.0
"""The longest life of a connection: a case that holds it is over by then."""
WAIT_TIMEOUT_MS = 10_000
"""How long a `wait` action waits for the messages by default."""
CLOSE_TIMEOUT_MS = 5_000
"""How long the server waits for the client's close frame after its own."""

OPCODES = {0: "continuation", 1: "text", 2: "binary", 8: "close", 9: "ping", 10: "pong"}
_LOG_TEXT = 200
# The most frames that the log of one connection keeps; it counts the rest.
_LOG_FRAMES = 1000
"""The first characters of a text frame that the log keeps."""


def accept_key(key: str) -> str:
    """The `Sec-WebSocket-Accept` value for a `Sec-WebSocket-Key`
    (RFC 6455 section 4.2.2)."""
    return base64.b64encode(hashlib.sha1((key + GUID).encode("ascii")).digest()).decode("ascii")


def encode_frame(
    opcode: int,
    payload: bytes = b"",
    *,
    fin: bool = True,
    mask: bytes | None = None,
    rsv: int = 0,
) -> bytes:
    """One frame (RFC 6455 section 5.2). A server frame has no `mask`; with a
    4-byte `mask` the payload is masked (a client frame, or a server frame
    that a client must reject)."""
    first = (0x80 if fin else 0) | (rsv << 4) | opcode
    length = len(payload)
    flag = 0x80 if mask is not None else 0
    if length < 126:
        head = struct.pack(">BB", first, flag | length)
    elif length < 1 << 16:
        head = struct.pack(">BBH", first, flag | 126, length)
    else:
        head = struct.pack(">BBQ", first, flag | 127, length)
    if mask is None:
        return head + payload
    return head + mask + _apply_mask(payload, mask)


def _apply_mask(payload: bytes, mask: bytes) -> bytes:
    """XOR of the payload with the 4-byte mask (section 5.3)."""
    if not payload:
        return b""
    # One big-integer XOR is much faster than a loop over 16 MiB.
    key = (mask * (len(payload) // 4 + 1))[: len(payload)]
    value = int.from_bytes(payload, "big") ^ int.from_bytes(key, "big")
    return value.to_bytes(len(payload), "big")


@dataclass
class Frame:
    """One decoded frame."""

    opcode: int
    fin: bool
    rsv: int
    masked: bool
    payload: bytes


class FrameTooLarge(Exception):
    """A frame header announces more than `MAX_FRAME` bytes."""


class FrameParser:
    """Decodes the frames of a byte stream, as they arrive in pieces. A
    payload above `max_frame` raises `FrameTooLarge` at its header, before
    the bytes are buffered."""

    def __init__(self, max_frame: int = MAX_FRAME) -> None:
        self._buffer = bytearray()
        self._max = max_frame

    def feed(self, data: bytes) -> list[Frame]:
        """Adds bytes and returns the frames that are complete."""
        self._buffer += data
        frames = []
        while (frame := self._next()) is not None:
            frames.append(frame)
        return frames

    def _next(self) -> Frame | None:
        buffer = self._buffer
        if len(buffer) < 2:
            return None
        first, second = buffer[0], buffer[1]
        length = second & 0x7F
        offset = 2
        if length == 126:
            if len(buffer) < 4:
                return None
            length = struct.unpack(">H", buffer[2:4])[0]
            offset = 4
        elif length == 127:
            if len(buffer) < 10:
                return None
            length = struct.unpack(">Q", buffer[2:10])[0]
            offset = 10
        if length > self._max:
            raise FrameTooLarge(length)
        masked = bool(second & 0x80)
        mask = b""
        if masked:
            if len(buffer) < offset + 4:
                return None
            mask = bytes(buffer[offset : offset + 4])
            offset += 4
        if len(buffer) < offset + length:
            return None
        payload = bytes(buffer[offset : offset + length])
        del buffer[: offset + length]
        if masked:
            payload = _apply_mask(payload, mask)
        return Frame(first & 0x0F, bool(first & 0x80), (first >> 4) & 7, masked, payload)


def _tokens(value: str | None) -> set[str]:
    """The lowercase comma-separated tokens of a header value."""
    return {token.strip().lower() for token in (value or "").split(",") if token.strip()}


def check_handshake(method: str, headers: Mapping[str, str | None]) -> str | None:
    """Why a request is not a valid WebSocket handshake (RFC 6455 section
    4.2.1), or `None` if it is. `headers` is read by its exact names."""
    if method != "GET":
        return "method"
    if "websocket" not in _tokens(headers.get("Upgrade")):
        return "upgrade"
    if "upgrade" not in _tokens(headers.get("Connection")):
        return "connection"
    if (headers.get("Sec-WebSocket-Version") or "").strip() != "13":
        return "version"
    try:
        if (
            len(base64.b64decode((headers.get("Sec-WebSocket-Key") or "").strip(), validate=True))
            != 16
        ):
            return "key"
    except (binascii.Error, ValueError):
        return "key"
    return None


def is_upgrade(headers: Mapping[str, str | None]) -> bool:
    """True if the request asks for an upgrade to `websocket`."""
    return "websocket" in _tokens(headers.get("Upgrade"))


def invalid_frames(kind: str) -> bytes:
    """The bytes of a frame (or two) that a correct server never sends, to
    measure how a client fails: see `INVALID_KINDS`."""
    mask = b"\x01\x02\x03\x04"
    match kind:
        case "utf8":
            return encode_frame(1, b"ok\xff\xfe")
        case "masked":
            return encode_frame(1, b"x", mask=mask)
        case "reserved_opcode":
            return encode_frame(3, b"x")
        case "reserved_control":
            return encode_frame(0xB, b"x")
        case "reserved_bits":
            return encode_frame(1, b"x", rsv=4)
        case "big_control":
            return encode_frame(9, b"x" * 126)
        case "fragmented_control":
            return encode_frame(9, b"x", fin=False)
        case "continuation_first":
            return encode_frame(0, b"x")
        case "interleaved":
            return encode_frame(1, b"a", fin=False) + encode_frame(1, b"b")
        case "close_one_byte":
            return encode_frame(8, b"\x03")
        case "close_bad_code":
            return encode_frame(8, struct.pack(">H", 1005))
        case "close_low_code":
            return encode_frame(8, struct.pack(">H", 999))
        case "close_bad_utf8":
            return encode_frame(8, struct.pack(">H", 1000) + b"\xff")
    raise ValueError(f"unknown invalid frame kind {kind!r}")


INVALID_KINDS = (
    "utf8",
    "masked",
    "reserved_opcode",
    "reserved_control",
    "reserved_bits",
    "big_control",
    "fragmented_control",
    "continuation_first",
    "interleaved",
    "close_one_byte",
    "close_bad_code",
    "close_low_code",
    "close_bad_utf8",
)
"""The values of the `invalid` action."""


def _close_payload(spec: Mapping[str, Any]) -> bytes:
    """The payload of a close frame from `{"code": N, "reason": "..."}`;
    without a code it is empty."""
    if "code" not in spec:
        return b""
    return struct.pack(">H", spec["code"]) + str(spec.get("reason", "")).encode("utf-8")


class Session:
    """One WebSocket connection of the case server: the handshake answer, a
    reader thread (it logs every frame, answers pings and the client's close,
    and echoes messages when asked) and the script of actions on the thread
    that calls `run`. `spec` is a `probe_cases.SocketSpec`; `entry` is the
    log entry of the handshake request, which gets the `socket` key."""

    def __init__(
        self,
        conn: socket.socket,
        spec: Any,
        entry: dict[str, Any] | None,
        lock: threading.Lock,
        stop: threading.Event,
    ) -> None:
        self.conn = conn
        self.spec = spec
        self.entry = entry
        self._lock = lock
        self._stop = stop
        self._send_lock = threading.Lock()
        self._state = threading.Condition()
        self.messages = 0
        """The data messages that the client has completed."""
        self.dead = False
        self.close_sent = False
        self.echo = False
        self.reset = False
        self._lead = 0
        self.frames: list[dict[str, Any]] = []
        self.frames_dropped = 0
        self.end = ""
        self._deadline = time.monotonic() + SESSION_S

    # --- the log ---------------------------------------------------------

    def _note(self, **fields: Any) -> None:
        """Adds fields to the `socket` object of the log entry."""
        if self.entry is not None:
            with self._lock:
                self.entry.setdefault("socket", {}).update(fields)

    def _log_frame(self, item: dict[str, Any]) -> None:
        if len(self.frames) >= _LOG_FRAMES:
            self.frames_dropped += 1
            self._note(frames_dropped=self.frames_dropped)
            return
        self.frames.append(item)
        if self.entry is not None:
            with self._lock:
                self.entry.setdefault("socket", {}).setdefault("frames", []).append(item)

    def _finish(self, end: str) -> None:
        """Records how the connection ended (the first reason stays)."""
        with self._state:
            if not self.end:
                self.end = end
                self._note(end=end)
            self.dead = True
            self._state.notify_all()

    # --- sending ---------------------------------------------------------

    def send(self, data: bytes) -> bool:
        """Sends bytes; `False` if the connection is gone."""
        if self.dead:
            return False
        try:
            with self._send_lock:
                self.conn.sendall(data)
        except OSError:
            self._finish("send-failed")
            return False
        return True

    def _sleep(self, ms: int) -> None:
        """Waits `ms` ms; ends early if the case ends."""
        if ms:
            self._stop.wait(ms / 1000)

    # --- the handshake ---------------------------------------------------

    def handshake(self, method: str, headers: Any, query: str) -> bool:
        """Answers the handshake; `True` if the connection is open as a
        WebSocket afterwards."""
        names = sorted({name.lower() for name in headers})
        protocols = [
            token.strip()
            for value in headers.get_all("Sec-WebSocket-Protocol") or []
            for token in value.split(",")
            if token.strip()
        ]
        self._note(
            query=query,
            version=headers.get("Sec-WebSocket-Version"),
            key_length=_key_length(headers.get("Sec-WebSocket-Key")),
            upgrade=headers.get("Upgrade"),
            connection=headers.get("Connection"),
            protocols=protocols,
            extensions=headers.get("Sec-WebSocket-Extensions"),
            user_agent=bool(headers.get("User-Agent")),
            header_names=names,
            frames=[],
        )
        problem = check_handshake(method, headers)
        spec = self.spec
        if problem is not None:
            self._note(status=400, problem=problem)
            self._http(400, [("Sec-WebSocket-Version", "13")] if problem == "version" else [])
            self._finish("refused")
            return False
        if spec.never:
            self._note(status=None)
            self._wait_for_end()
            return False
        if spec.refuse is not None:
            self._note(status=spec.refuse)
            self._http(spec.refuse, list(spec.headers))
            self._finish("refused")
            return False
        key = headers.get("Sec-WebSocket-Key").strip()
        accept = accept_key(key[::-1] if spec.bad_accept else key)
        answer = [
            ("Upgrade", "websocket"),
            ("Connection", "Upgrade"),
            ("Sec-WebSocket-Accept", accept),
        ]
        chosen = spec.fixed_protocol
        if chosen is None and protocols and spec.protocol != "none":
            chosen = protocols[0] if spec.protocol == "first" else protocols[-1]
        if chosen is not None:
            answer.append(("Sec-WebSocket-Protocol", chosen))
        answer += list(spec.headers)
        self._note(status=101, chosen=chosen)
        head = "HTTP/1.1 101 Switching Protocols\r\n"
        head += "".join(f"{name}: {value}\r\n" for name, value in answer) + "\r\n"
        return self.send(head.encode("latin-1"))

    def _http(self, status: int, headers: Sequence[tuple[str, str]]) -> None:
        """A plain HTTP answer without a body (a refused handshake)."""
        head = f"HTTP/1.1 {status} Refused\r\nContent-Length: 0\r\nConnection: close\r\n"
        head += "".join(f"{name}: {value}\r\n" for name, value in headers) + "\r\n"
        self.send(head.encode("latin-1"))

    def _wait_for_end(self) -> None:
        """Holds the connection (a server that never answers) until the
        client leaves, the case ends or the session's time is out."""
        while not self._stop.is_set() and time.monotonic() < self._deadline:
            try:
                if self.conn.recv(1, socket.MSG_PEEK | socket.MSG_DONTWAIT) == b"":
                    self._finish("tcp-eof")
                    return
            except BlockingIOError:
                pass
            except OSError:
                self._finish("reset")
                return
            self._stop.wait(0.05)
        self._finish("stop" if self._stop.is_set() else "timeout")

    # --- the reader ------------------------------------------------------

    def _read(self) -> None:
        """The reader thread: frames in, log, automatic answers."""
        parser = FrameParser()
        message_opcode = 0
        message = bytearray()
        try:
            while not self.dead:
                try:
                    data = self.conn.recv(65536)
                except OSError:
                    self._finish("reset" if not self._stop.is_set() else "stop")
                    return
                if not data:
                    self._finish("tcp-eof")
                    return
                try:
                    frames = parser.feed(data)
                except FrameTooLarge as error:
                    self._log_frame({"op": "too-large", "len": int(str(error))})
                    self._send_close(1009, "too large")
                    self._finish("too-large")
                    return
                for frame in frames:
                    message_opcode, message = self._frame(frame, message_opcode, message)
        finally:
            with self._state:
                self.dead = True
                self._state.notify_all()

    def _frame(self, frame: Frame, opcode: int, message: bytearray) -> tuple[int, bytearray]:
        """Handles one client frame; returns the message in progress."""
        item: dict[str, Any] = {
            "op": OPCODES.get(frame.opcode, f"opcode-{frame.opcode}"),
            "fin": frame.fin,
            "masked": frame.masked,
            "len": len(frame.payload),
        }
        if frame.opcode == 1:
            item["text"] = frame.payload.decode("utf-8", "replace")[:_LOG_TEXT]
        elif frame.opcode == 2:
            item["hex"] = frame.payload[:16].hex()
        elif frame.opcode == 8:
            item["code"], item["reason"] = self._close_fields(frame.payload)
        self._log_frame(item)
        if not frame.masked:
            # RFC 6455 section 5.1: the server fails the connection.
            self._send_close(1002, "unmasked")
            self._finish("unmasked")
        elif frame.opcode == 9:
            self.send(encode_frame(10, frame.payload))
        elif frame.opcode == 8:
            self._on_close(frame.payload)
        elif frame.opcode in (1, 2) and opcode:
            # RFC 6455 section 5.4: a data frame inside a fragmented message.
            self._send_close(1002, "unfinished message")
            self._finish("protocol")
        elif frame.opcode in (1, 2):
            opcode, message = frame.opcode, bytearray(frame.payload)
            opcode = self._maybe_complete(frame, opcode, message)
        elif frame.opcode == 0 and not opcode:
            self._send_close(1002, "stray continuation")
            self._finish("protocol")
        elif frame.opcode == 0:
            if len(message) + len(frame.payload) > MAX_FRAME:
                self._send_close(1009, "too large")
                self._finish("too-large")
                return 0, bytearray()
            message += frame.payload
            opcode = self._maybe_complete(frame, opcode, message)
        return opcode, message

    def _maybe_complete(self, frame: Frame, opcode: int, message: bytearray) -> int:
        """Counts a message that `frame` ends and echoes it; returns the opcode of the
        message still in progress (0: none)."""
        if not frame.fin:
            return opcode
        with self._state:
            self.messages += 1
            self._state.notify_all()
        if self.echo and opcode in (1, 2):
            self.send(encode_frame(opcode, bytes(message)))
        return 0

    @staticmethod
    def _close_fields(payload: bytes) -> tuple[int | None, str]:
        if len(payload) < 2:
            return None, ""
        return struct.unpack(">H", payload[:2])[0], payload[2:].decode("utf-8", "replace")

    def _on_close(self, payload: bytes) -> None:
        """The client's close frame: answer it with the same payload and end
        the connection, unless the script says `reply_close: false` (then
        the server stays silent and open: a server that never finishes the
        closing handshake) or the server closed first."""
        if not self.spec.reply_close:
            return
        if not self.close_sent:
            self.close_sent = True
            self.send(encode_frame(8, payload))
        self._finish("close-frame")
        self._shutdown()

    def _send_close(self, code: int, reason: str) -> None:
        if not self.close_sent:
            self.close_sent = True
            self.send(encode_frame(8, struct.pack(">H", code) + reason.encode()))

    def _shutdown(self, how: int = socket.SHUT_RDWR) -> None:
        with contextlib.suppress(OSError):
            self.conn.shutdown(how)

    # --- the script ------------------------------------------------------

    def run(self, method: str, headers: Any, query: str) -> None:
        """Runs the whole connection: the handshake, then the actions. It
        returns when the connection is over."""
        try:
            if not self.handshake(method, headers, query):
                return
            # Leading `echo` actions apply before the first frame is read.
            while self._lead < len(self.spec.actions) and _is_plain_echo(
                self.spec.actions[self._lead]
            ):
                self.echo = bool(self.spec.actions[self._lead]["echo"])
                self._lead += 1
            reader = threading.Thread(target=self._read, daemon=True)
            reader.start()
            self._actions()
            if self.reset:
                # A RST needs the close of the last reference: stop the reader first.
                self._shutdown(socket.SHUT_RD)
                reader.join(2)
                self.conn.close()
            else:
                self._shutdown()
                reader.join(2)
        finally:
            self._finish("server-close")
            self._shutdown()

    def _actions(self) -> None:
        for action in self.spec.actions[self._lead :]:
            if self.dead or self._stop.is_set():
                return
            self._sleep(action.get("delay_ms", 0))
            if self.dead or self._stop.is_set():
                return
            if not self._action(action):
                return
        self._hold()

    def _hold(self) -> None:
        """Keeps the connection open until it ends, the case ends or the
        session's time is out."""
        with self._state:
            while not self.dead and not self._stop.is_set():
                left = self._deadline - time.monotonic()
                if left <= 0:
                    self._finish("timeout")
                    return
                self._state.wait(min(left, 0.2))
        if self._stop.is_set():
            self._finish("stop")

    def _action(self, action: Mapping[str, Any]) -> bool:
        """Runs one action; `False` ends the script."""
        match next(key for key in action if key not in ("delay_ms", "timeout_ms")):
            case "send":
                self.send(encode_frame(1, action["send"].encode("utf-8")))
            case "binary":
                self.send(encode_frame(2, base64.b64decode(action["binary"])))
            case "fragments":
                self._fragments(action["fragments"])
            case "ping":
                self.send(encode_frame(9, action["ping"].encode("utf-8")))
            case "pong":
                self.send(encode_frame(10, action["pong"].encode("utf-8")))
            case "echo":
                self.echo = bool(action["echo"])
            case "wait":
                self._wait(action["wait"], action.get("timeout_ms", WAIT_TIMEOUT_MS))
            case "invalid":
                self.send(invalid_frames(action["invalid"]))
            case "raw":
                self.send(base64.b64decode(action["raw"]))
            case "close":
                self._close(action["close"], action.get("timeout_ms", CLOSE_TIMEOUT_MS))
                return False
            case "drop":
                self._drop(action["drop"])
                return False
            case "hold":
                self._hold()
                return False
        return True

    def _fragments(self, spec: Mapping[str, Any]) -> None:
        """A message in frames: the first has the opcode, the others are
        continuations, the last has FIN; `ping_between` sends a ping after
        each frame but the last; `gap_ms` waits between frames."""
        binary = spec.get("kind", "text") == "binary"
        parts = [
            base64.b64decode(part) if binary else part.encode("utf-8") for part in spec["parts"]
        ]
        for index, part in enumerate(parts):
            last = index == len(parts) - 1
            opcode = (2 if binary else 1) if index == 0 else 0
            if not self.send(encode_frame(opcode, part, fin=last)):
                return
            if not last:
                if spec.get("ping_between"):
                    self.send(encode_frame(9, b"between"))
                self._sleep(spec.get("gap_ms", 0))

    def _wait(self, count: int, timeout_ms: int) -> None:
        """Waits until the client has sent `count` messages in all."""
        end = time.monotonic() + timeout_ms / 1000
        with self._state:
            while self.messages < count and not self.dead and not self._stop.is_set():
                left = end - time.monotonic()
                if left <= 0:
                    return
                self._state.wait(min(left, 0.2))

    def _close(self, spec: Mapping[str, Any], timeout_ms: int) -> None:
        """Sends a close frame and waits for the client's, then ends the
        TCP connection (RFC 6455 section 7.1.1)."""
        self.close_sent = True
        self.send(encode_frame(8, _close_payload(spec)))
        end = time.monotonic() + timeout_ms / 1000
        with self._state:
            while not self.dead and not self._stop.is_set():
                left = end - time.monotonic()
                if left <= 0:
                    break
                self._state.wait(min(left, 0.2))
        self._finish("server-close")

    def _drop(self, how: object) -> None:
        """Ends the TCP connection without a close frame; `"reset"` sends
        a RST instead of a FIN (`run` closes the socket)."""
        if how == "reset":
            self.reset = True
            with contextlib.suppress(OSError):
                self.conn.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        self._finish("server-drop")


def _is_plain_echo(action: Mapping[str, Any]) -> bool:
    """An `echo` action without a delay."""
    return "echo" in action and not action.get("delay_ms")


def _key_length(key: str | None) -> int | None:
    """The decoded length of a `Sec-WebSocket-Key` (16 for a valid one)."""
    try:
        return len(base64.b64decode((key or "").strip(), validate=True)) if key else None
    except (binascii.Error, ValueError):
        return -1
