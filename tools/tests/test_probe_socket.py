"""Tests of the sockets and event streams of the probe tool (M27 step 1): the
frames and the handshake (`probe_socket.py`), the `socket` and `answers` keys of
a resource, the log of the case server, and a small case in Chromium."""

import asyncio
import base64
import http.client
import json
import socket
import threading
import time
from pathlib import Path
from urllib.parse import urlsplit

import pytest

from swbtools import paths, probe_socket
from swbtools.browser import in_chromium
from swbtools.probe import _probe_all
from swbtools.probe_cases import ProbeError, SocketSpec, parse_cases, read_cases
from swbtools.probe_server import CaseServer, serve_case
from swbtools.probe_socket import (
    INVALID_KINDS,
    FrameParser,
    FrameTooLarge,
    accept_key,
    check_handshake,
    encode_frame,
    invalid_frames,
)

PROBES = paths.repo_root() / "tools" / "probes"
KEY = "dGhlIHNhbXBsZSBub25jZQ=="
MASK = b"\x37\xfa\x21\x3d"


def case_json(resources: dict, **overrides: object) -> str:
    case = {"name": "a", "html": "<p>x", "measure": [{"js": "1"}], "resources": resources}
    case.update(overrides)
    return json.dumps({"cases": [case]})


# --- Frames and handshake ---------------------------------------------------


def test_accept_key_is_the_example_of_the_rfc():
    # RFC 6455 section 1.3.
    assert accept_key(KEY) == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="


def test_masked_frames_decode_as_in_the_rfc():
    # RFC 6455 section 5.7: a single-frame masked text message "Hello".
    data = bytes.fromhex("818537fa213d7f9f4d5158")
    (frame,) = FrameParser().feed(data)
    assert (frame.opcode, frame.fin, frame.masked, frame.payload) == (1, True, True, b"Hello")
    assert encode_frame(1, b"Hello", mask=MASK) == data
    assert encode_frame(1, b"Hello") == bytes.fromhex("810548656c6c6f")


@pytest.mark.parametrize("size", [0, 1, 125, 126, 127, 65535, 65536, 100_000])
def test_frame_sizes_round_trip_in_pieces(size):
    payload = bytes(i % 251 for i in range(size))
    data = encode_frame(2, payload, mask=MASK) + encode_frame(9, b"p", fin=False, mask=MASK)
    parser = FrameParser()
    frames = []
    for index in range(0, len(data), 7):
        frames += parser.feed(data[index : index + 7])
    assert [(f.opcode, f.fin, len(f.payload)) for f in frames] == [(2, True, size), (9, False, 1)]
    assert frames[0].payload == payload


def test_frame_header_over_the_cap_raises_before_the_payload_arrives():
    parser = FrameParser(max_frame=1000)
    parser.feed(encode_frame(2, b"x" * 1000, mask=MASK))
    with pytest.raises(FrameTooLarge):
        parser.feed(encode_frame(2, b"x" * 1001, mask=MASK)[:14])


def test_reserved_bits_and_opcodes_decode_as_they_are():
    (frame,) = FrameParser().feed(encode_frame(3, b"x", rsv=4, mask=MASK))
    assert (frame.opcode, frame.rsv) == (3, 4)


def test_handshake_check():
    good = {
        "Upgrade": "WebSocket",
        "Connection": "keep-alive, Upgrade",
        "Sec-WebSocket-Version": "13",
        "Sec-WebSocket-Key": KEY,
    }
    assert check_handshake("GET", good) is None
    assert check_handshake("POST", good) == "method"
    assert check_handshake("GET", {**good, "Upgrade": "h2c"}) == "upgrade"
    assert check_handshake("GET", {**good, "Connection": "close"}) == "connection"
    assert check_handshake("GET", {**good, "Sec-WebSocket-Version": "8"}) == "version"
    assert check_handshake("GET", {**good, "Sec-WebSocket-Key": "abc"}) == "key"
    assert check_handshake("GET", {**good, "Sec-WebSocket-Key": ""}) == "key"


def test_every_invalid_frame_kind_is_bytes():
    for kind in INVALID_KINDS:
        assert invalid_frames(kind)
    with pytest.raises(ValueError):
        invalid_frames("nope")


# --- The case file ----------------------------------------------------------


def test_socket_and_answers_parse():
    (case,) = parse_cases(
        case_json(
            {
                "s": {
                    "socket": {
                        "protocol": "last",
                        "headers": {"Set-Cookie": "a=1"},
                        "actions": [
                            {"send": "hi", "delay_ms": 10},
                            {"binary": "AQI="},
                            {"fragments": {"parts": ["a", "b"], "ping_between": True}},
                            {"wait": 2, "timeout_ms": 500},
                            {"close": {"code": 4000, "reason": "r"}},
                        ],
                    }
                },
                "e": {
                    "content_type": "text/event-stream",
                    "headers": {"X-A": "1"},
                    "answers": [
                        {"text": "data: a\n\n", "hold_ms": 100},
                        {"status": 204, "headers": {"X-B": "2"}},
                    ],
                },
            }
        )
    )
    socket_spec = case.resources[0].socket
    assert isinstance(socket_spec, SocketSpec)
    assert socket_spec.protocol == "last"
    assert socket_spec.headers == (("Set-Cookie", "a=1"),)
    assert len(socket_spec.actions) == 5
    first, second = case.resources[1].answers
    # An answer takes the type and headers of its resource unless it has its own.
    assert (first.content_type, first.headers, first.hold_ms) == (
        "text/event-stream",
        (("X-A", "1"),),
        100,
    )
    assert (second.status, second.headers) == (204, (("X-B", "2"),))


@pytest.mark.parametrize(
    "resource",
    [
        {"socket": {"nope": 1}},
        {"socket": {"protocol": "middle"}},
        {"socket": {"refuse": 99}},
        {"socket": {"actions": [{"send": 1}]}},
        {"socket": {"actions": [{"send": "a", "ping": "b"}]}},
        {"socket": {"actions": [{"delay_ms": 5}]}},
        {"socket": {"actions": [{"send": "a", "timeout_ms": 5}]}},
        {"socket": {"actions": [{"binary": "!!"}]}},
        {"socket": {"actions": [{"invalid": "weird"}]}},
        {"socket": {"actions": [{"close": {"reason": "x"}}]}},
        {"socket": {"actions": [{"close": {"code": "1000"}}]}},
        {"socket": {"actions": [{"ping": "x" * 126}]}},
        {"socket": {"actions": [{"fragments": {"parts": []}}]}},
        {"socket": {"actions": [{"drop": "slowly"}]}},
        {"text": "", "hold_ms": 20_000},
        {"text": "", "answers": [{"options": "deny"}]},
        {"text": "", "answers": ["x"]},
        {"text": 1},
        {},
    ],
)
def test_bad_socket_and_answer_keys_are_errors(resource):
    with pytest.raises(ProbeError):
        parse_cases(case_json({"r": resource}))


# --- The server -------------------------------------------------------------


class Client:
    """A raw WebSocket client for the tests: masked frames out, frames in."""

    def __init__(self, server: CaseServer, path: str, headers: dict | None = None, origin=None):
        parts = urlsplit(origin or server.origin)
        self.sock = socket.create_connection((parts.hostname, parts.port), timeout=5)
        sent = {
            "Host": f"{parts.hostname}:{parts.port}",
            "Upgrade": "websocket",
            "Connection": "Upgrade",
            "Sec-WebSocket-Key": KEY,
            "Sec-WebSocket-Version": "13",
            "Origin": "http://page.test",
            "User-Agent": "test",
            **(headers or {}),
        }
        request = f"GET {path} HTTP/1.1\r\n" + "".join(f"{k}: {v}\r\n" for k, v in sent.items())
        self.sock.sendall(request.encode() + b"\r\n")
        self.parser = FrameParser()
        self.buffer = b""
        self.frames: list = []
        self.head = self._read_head()

    def _read_head(self) -> str:
        data = b""
        while b"\r\n\r\n" not in data:
            chunk = self.sock.recv(1)
            if not chunk:
                break
            data += chunk
        return data.decode("latin-1")

    @property
    def status(self) -> int:
        return int(self.head.split(" ")[1]) if self.head else 0

    def header(self, name: str) -> str | None:
        for line in self.head.split("\r\n")[1:]:
            key, _, value = line.partition(":")
            if key.lower() == name.lower():
                return value.strip()
        return None

    def send(self, opcode: int, payload: bytes = b"", fin: bool = True, mask=MASK) -> None:
        self.sock.sendall(encode_frame(opcode, payload, fin=fin, mask=mask))

    def next(self):
        """The next frame; `None` at the end of the connection."""
        while not self.frames:
            try:
                data = self.sock.recv(65536)
            except (TimeoutError, ConnectionResetError) as error:
                return type(error).__name__
            if not data:
                return None
            self.frames += self.parser.feed(data)
        return self.frames.pop(0)

    def close(self) -> None:
        self.sock.close()


def served(tmp_path: Path, resources: dict, number: int = 1) -> tuple[CaseServer, str]:
    (case,) = parse_cases(case_json(resources))
    server = CaseServer(tmp_path)
    serve_case(case, number, tmp_path, server)
    return server, f"/case-{number}"


def log_of(server: CaseServer, folder: str) -> list:
    parts = urlsplit(server.origin)
    connection = http.client.HTTPConnection(parts.hostname, parts.port)
    connection.request("GET", f"{folder}/__log")
    entries = json.loads(connection.getresponse().read())
    connection.close()
    return entries


def wait_for(test, seconds: float = 5.0) -> None:
    end = time.monotonic() + seconds
    while not test():
        assert time.monotonic() < end, "timed out"
        time.sleep(0.01)


def test_handshake_answers_with_the_accept_key_and_logs_the_request(tmp_path):
    server, folder = served(tmp_path, {"s": {"socket": {"protocol": "last"}}})
    try:
        client = Client(
            server,
            f"{folder}/s?a=1&b=2",
            {
                "Sec-WebSocket-Protocol": "one, two",
                "Sec-WebSocket-Extensions": "permessage-deflate",
                "Cookie": "k=v",
            },
        )
        assert client.status == 101
        assert client.header("Sec-WebSocket-Accept") == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        assert client.header("Sec-WebSocket-Protocol") == "two"
        client.send(1, "hé".encode())
        client.send(2, b"\x00\x01\xff")
        client.send(9, b"ping")
        assert client.next().opcode == 10
        client.send(8, b"\x0f\xa0bye")
        close = client.next()
        assert (close.opcode, close.payload) == (8, b"\x0f\xa0bye")
        assert client.next() is None
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end"))
        (entry,) = log_of(server, folder)
    finally:
        server.close()
    assert (entry["method"], entry["path"], entry["origin"], entry["cookie"]) == (
        "GET",
        "s",
        "http://page.test",
        "k=v",
    )
    info = entry["socket"]
    assert (info["query"], info["version"], info["key_length"]) == ("a=1&b=2", "13", 16)
    assert info["protocols"] == ["one", "two"]
    assert info["extensions"] == "permessage-deflate"
    assert (info["user_agent"], info["status"], info["chosen"]) == (True, 101, "two")
    assert "sec-websocket-key" in info["header_names"]
    assert info["frames"] == [
        {"op": "text", "fin": True, "masked": True, "len": 3, "text": "hé"},
        {"op": "binary", "fin": True, "masked": True, "len": 3, "hex": "0001ff"},
        {"op": "ping", "fin": True, "masked": True, "len": 4},
        {"op": "close", "fin": True, "masked": True, "len": 5, "code": 4000, "reason": "bye"},
    ]
    assert info["end"] == "close-frame"


def test_protocol_selection_headers_and_refusals(tmp_path):
    server, folder = served(
        tmp_path,
        {
            "first": {"socket": {"protocol": "first"}},
            "none": {"socket": {}},
            "fixed": {"socket": {"fixed_protocol": "other", "headers": {"Set-Cookie": "s=1"}}},
            "bad": {"socket": {"bad_accept": True}},
            "no": {"socket": {"refuse": 403}},
            "redirect": {"socket": {"refuse": 302, "headers": {"Location": "$OTHER/x"}}},
        },
    )
    try:
        offered = {"Sec-WebSocket-Protocol": "a, b"}
        clients = {
            name: Client(server, f"{folder}/{name}", offered)
            for name in ("first", "none", "fixed", "bad", "no", "redirect")
        }
        assert clients["first"].header("Sec-WebSocket-Protocol") == "a"
        assert clients["none"].header("Sec-WebSocket-Protocol") is None
        assert clients["fixed"].header("Sec-WebSocket-Protocol") == "other"
        assert clients["fixed"].header("Set-Cookie") == "s=1"
        assert clients["bad"].header("Sec-WebSocket-Accept") != accept_key(KEY)
        assert clients["no"].status == 403
        assert clients["redirect"].status == 302
        assert clients["redirect"].header("Location") == f"{server.other_origin}/x"
        for client in clients.values():
            client.close()
        # A request that is no handshake gets 400 (and 426 for a wrong version).
        bad = Client(server, f"{folder}/first", {"Sec-WebSocket-Version": "8"})
        assert bad.status == 400
        assert bad.header("Sec-WebSocket-Version") == "13"
    finally:
        server.close()


def test_a_plain_request_to_a_socket_resource_gets_the_resource(tmp_path):
    server, folder = served(tmp_path, {"s": {"text": "plain", "socket": {}}})
    try:
        parts = urlsplit(server.origin)
        connection = http.client.HTTPConnection(parts.hostname, parts.port)
        connection.request("GET", f"{folder}/s")
        assert connection.getresponse().read() == b"plain"
    finally:
        server.close()


def test_the_script_sends_messages_in_order(tmp_path):
    actions = [
        {"send": "text"},
        {"binary": base64.b64encode(b"\x01\x02").decode()},
        {"fragments": {"parts": ["a", "b", "c"], "ping_between": True}},
        {"fragments": {"kind": "binary", "parts": ["AQ==", "Ag=="]}},
        {"ping": "p"},
        {"pong": "q"},
        {"close": {"code": 4001, "reason": "done"}},
    ]
    server, folder = served(tmp_path, {"s": {"socket": {"actions": actions}}})
    try:
        client = Client(server, f"{folder}/s")
        got = []
        while (frame := client.next()) is not None and frame.opcode != 8:
            got.append((frame.opcode, frame.fin, frame.payload))
        assert got == [
            (1, True, b"text"),
            (2, True, b"\x01\x02"),
            (1, False, b"a"),
            (9, True, b"between"),
            (0, False, b"b"),
            (9, True, b"between"),
            (0, True, b"c"),
            (2, False, b"\x01"),
            (0, True, b"\x02"),
            (9, True, b"p"),
            (10, True, b"q"),
        ]
        assert frame.payload == b"\x0f\xa1done"
        # The server waits for the client's close frame, then ends TCP.
        client.send(8, b"\x0f\xa1")
        assert client.next() is None
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end"))
        info = log_of(server, folder)[0]["socket"]
        assert info["end"] == "close-frame"
    finally:
        server.close()


def test_echo_and_wait_run_until_the_messages_came(tmp_path):
    actions = [
        {"echo": True},
        {"wait": 2},
        {"echo": False},
        {"send": "after"},
        {"wait": 3, "timeout_ms": 3000},
        {"close": {"code": 1000}},
    ]
    server, folder = served(tmp_path, {"s": {"socket": {"actions": actions}}})
    try:
        client = Client(server, f"{folder}/s")
        client.send(1, b"one")
        client.send(2, b"\x07")
        assert [(f.opcode, f.payload) for f in (client.next(), client.next())] == [
            (1, b"one"),
            (2, b"\x07"),
        ]
        assert client.next().payload == b"after"
        # A fragmented message counts once, and is echoed whole while echo is on.
        client.send(1, b"not ", fin=False)
        client.send(0, b"echoed")
        assert client.next().opcode == 8
        client.send(8, b"\x03\xe8")
        assert client.next() is None
    finally:
        server.close()


def test_echo_joins_fragments(tmp_path):
    server, folder = served(tmp_path, {"s": {"socket": {"actions": [{"echo": True}]}}})
    try:
        client = Client(server, f"{folder}/s")
        client.send(1, b"ab", fin=False)
        client.send(0, b"cd", fin=False)
        client.send(0, b"ef")
        frame = client.next()
        assert (frame.opcode, frame.fin, frame.payload) == (1, True, b"abcdef")
    finally:
        server.close()


def test_wait_ends_at_its_timeout(tmp_path):
    actions = [{"wait": 5, "timeout_ms": 100}, {"send": "late"}]
    server, folder = served(tmp_path, {"s": {"socket": {"actions": actions}}})
    try:
        client = Client(server, f"{folder}/s")
        start = time.monotonic()
        assert client.next().payload == b"late"
        assert 0.09 < time.monotonic() - start < 3
    finally:
        server.close()


def test_delay_and_drop(tmp_path):
    actions = [{"send": "x", "delay_ms": 150}, {"drop": True}]
    server, folder = served(
        tmp_path,
        {
            "d": {"socket": {"actions": actions}},
            "r": {"socket": {"actions": [{"drop": "reset"}]}},
        },
    )
    try:
        client = Client(server, f"{folder}/d")
        start = time.monotonic()
        assert client.next().payload == b"x"
        assert time.monotonic() - start >= 0.14
        assert client.next() is None
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end") == "server-drop")
        reset = Client(server, f"{folder}/r")
        assert reset.next() in (None, "ConnectionResetError")
    finally:
        server.close()


def test_a_close_without_a_reply_and_the_hold_action(tmp_path):
    server, folder = served(
        tmp_path,
        {
            "n": {"socket": {"reply_close": False, "actions": [{"hold": True}]}},
            "h": {"socket": {"actions": [{"send": "a"}, {"hold": True}, {"send": "never"}]}},
        },
    )
    try:
        quiet = Client(server, f"{folder}/n")
        quiet.send(8, b"\x03\xe8")
        quiet.sock.settimeout(0.3)
        assert quiet.next() == "TimeoutError"
        quiet.close()
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end") == "tcp-eof")
        held = Client(server, f"{folder}/h")
        assert held.next().payload == b"a"
        held.sock.settimeout(0.3)
        assert held.next() == "TimeoutError"
    finally:
        server.close()


@pytest.mark.parametrize("kind", INVALID_KINDS)
def test_invalid_frames_arrive_as_sent(tmp_path, kind):
    server, folder = served(tmp_path, {"s": {"socket": {"actions": [{"invalid": kind}]}}})
    try:
        client = Client(server, f"{folder}/s")
        client.sock.settimeout(2)
        data = client.sock.recv(4096)
        assert data == invalid_frames(kind)
    finally:
        server.close()


def test_raw_bytes_and_a_frame_over_the_cap(tmp_path):
    raw = base64.b64encode(b"\x81\x02hi").decode()
    server, folder = served(tmp_path, {"s": {"socket": {"actions": [{"raw": raw}]}}})
    try:
        client = Client(server, f"{folder}/s")
        assert client.next().payload == b"hi"
        # A header for 17 MiB closes with 1009 before the payload is read.
        client.sock.sendall(encode_frame(2, b"", mask=MASK)[:1] + bytes([0x80 | 127]))
        client.sock.sendall((17 << 20).to_bytes(8, "big") + MASK)
        close = client.next()
        assert (close.opcode, close.payload[:2]) == (8, (1009).to_bytes(2, "big"))
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end"))
        frames = log_of(server, folder)[0]["socket"]["frames"]
        assert frames == [{"op": "too-large", "len": 17 << 20}]
    finally:
        server.close()


def test_an_unmasked_client_frame_fails_the_connection(tmp_path):
    server, folder = served(tmp_path, {"s": {"socket": {}}})
    try:
        client = Client(server, f"{folder}/s")
        client.send(1, b"x", mask=None)
        close = client.next()
        assert (close.opcode, close.payload[:2]) == (8, (1002).to_bytes(2, "big"))
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end"))
        assert log_of(server, folder)[0]["socket"]["frames"][0]["masked"] is False
    finally:
        server.close()


def test_a_handshake_that_is_never_answered_ends_with_the_client(tmp_path):
    server, folder = served(tmp_path, {"s": {"socket": {"never": True}}})
    try:
        parts = urlsplit(server.origin)
        sock = socket.create_connection((parts.hostname, parts.port))
        request = (
            f"GET {folder}/s HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {KEY}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        sock.sendall(request.encode())
        sock.settimeout(0.3)
        with pytest.raises(TimeoutError):
            sock.recv(1)
        sock.close()
        wait_for(lambda: log_of(server, folder)[0]["socket"].get("end") == "tcp-eof")
        assert log_of(server, folder)[0]["socket"]["status"] is None
    finally:
        server.close()


def test_close_ends_every_connection_and_thread(tmp_path):
    server, folder = served(
        tmp_path,
        {
            "s": {"socket": {"actions": [{"hold": True}]}},
            "n": {"socket": {"never": True}},
        },
    )
    before = threading.active_count()
    clients = [Client(server, f"{folder}/s") for _ in range(3)]
    parts = urlsplit(server.origin)
    never = socket.create_connection((parts.hostname, parts.port))
    never.sendall(
        (
            f"GET {folder}/n HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {KEY}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        ).encode()
    )
    wait_for(lambda: len(server._sessions) == 4)
    server.close()
    assert not server._sessions
    for client in clients:
        assert client.next() is None
    never.close()
    wait_for(lambda: threading.active_count() <= before - 0)


def test_bad_fragmentation_fails_the_connection(tmp_path):
    server, folder = served(tmp_path, {"s": {"socket": {"actions": [{"hold": True}]}}})
    try:
        stray = Client(server, f"{folder}/s")
        stray.send(0, b"x")
        frame = stray.next()
        assert (frame.opcode, frame.payload[:2]) == (8, (1002).to_bytes(2, "big"))
        stray.close()
        mixed = Client(server, f"{folder}/s")
        mixed.send(1, b"a", fin=False)
        mixed.send(1, b"b")
        frame = mixed.next()
        assert (frame.opcode, frame.payload[:2]) == (8, (1002).to_bytes(2, "big"))
        mixed.close()
        ends = [entry["socket"].get("end") for entry in log_of(server, folder)]
        assert ends == ["protocol", "protocol"]
    finally:
        server.close()


def test_a_message_of_many_frames_has_the_cap_and_the_log_a_limit(tmp_path, monkeypatch):
    monkeypatch.setattr(probe_socket, "MAX_FRAME", 64)
    monkeypatch.setattr(probe_socket, "_LOG_FRAMES", 5)
    server, folder = served(tmp_path, {"s": {"socket": {"actions": [{"hold": True}]}}})
    try:
        client = Client(server, f"{folder}/s")
        client.send(2, b"x" * 40, fin=False)
        client.send(0, b"x" * 40, fin=False)
        frame = client.next()
        assert (frame.opcode, frame.payload[:2]) == (8, (1009).to_bytes(2, "big"))
        client.close()
        many = Client(server, f"{folder}/s")
        for _ in range(8):
            many.send(9, b"p")
        for _ in range(8):
            assert many.next().opcode == 10
        many.close()
        entries = log_of(server, folder)
        assert entries[0]["socket"]["end"] == "too-large"
        assert len(entries[1]["socket"]["frames"]) == 5
        assert entries[1]["socket"]["frames_dropped"] == 3
    finally:
        server.close()


def test_close_joins_the_threads_of_held_streams(tmp_path):
    server, folder = served(tmp_path, {"e": {"text": "a", "hold_ms": 10_000}})
    parts = urlsplit(server.origin)
    sock = socket.create_connection((parts.hostname, parts.port), timeout=5)
    sock.sendall(f"GET {folder}/e HTTP/1.1\r\nHost: x\r\n\r\n".encode())
    data = b""
    while not data.endswith(b"a"):
        data += sock.recv(4096)
    wait_for(lambda: len(server._holds) == 1)
    (thread,) = server._holds.values()
    server.close()
    assert not thread.is_alive()
    sock.close()


# --- Per-request answers and held streams -----------------------------------


def http_get(server: CaseServer, path: str, headers: dict | None = None, timeout: float = 5):
    parts = urlsplit(server.origin)
    connection = http.client.HTTPConnection(parts.hostname, parts.port, timeout=timeout)
    connection.request("GET", path, headers=headers or {})
    return connection, connection.getresponse()


def test_answers_go_by_request_and_the_last_repeats(tmp_path):
    resources = {
        "e": {
            "content_type": "text/event-stream",
            "headers": {"X-Common": "c"},
            "answers": [
                {"text": "data: one\n\n"},
                {"status": 204, "headers": {"X-Own": "o"}},
                {"status": 500, "text": "data: bad\n\n", "content_type": "text/plain"},
            ],
        }
    }
    server, folder = served(tmp_path, resources)
    try:
        seen = []
        for index in range(5):
            headers = {"Last-Event-ID": "7"} if index else {}
            connection, response = http_get(server, f"{folder}/e", headers)
            seen.append(
                (
                    response.status,
                    response.getheader("Content-Type"),
                    response.getheader("X-Common"),
                    response.getheader("X-Own"),
                    response.read(),
                )
            )
            connection.close()
        assert seen == [
            (200, "text/event-stream", "c", None, b"data: one\n\n"),
            (204, "text/event-stream", None, "o", b""),
            (500, "text/plain", "c", None, b"data: bad\n\n"),
            (500, "text/plain", "c", None, b"data: bad\n\n"),
            (500, "text/plain", "c", None, b"data: bad\n\n"),
        ]
        entries = log_of(server, folder)
        assert [e["answer"] for e in entries] == [0, 1, 2, 2, 2]
        assert [e["headers"].get("last-event-id") for e in entries] == [None, "7", "7", "7", "7"]
        # Loading the page again starts the list over.
        (tmp_path / "case-1" / "case-1.html").write_text("<p>")
        http_get(server, f"{folder}/case-1.html")[1].read()
        assert http_get(server, f"{folder}/e")[1].status == 200
    finally:
        server.close()


def test_an_answer_can_have_parts_cut_and_a_delay(tmp_path):
    resources = {
        "e": {
            "answers": [
                {"text": "a", "parts": [[50, "b"]], "delay_ms": 60},
                {"text": "x", "cut": True},
            ]
        }
    }
    server, folder = served(tmp_path, resources)
    try:
        start = time.monotonic()
        connection, response = http_get(server, f"{folder}/e")
        assert response.read() == b"ab"
        assert time.monotonic() - start >= 0.1
        connection.close()
        connection, response = http_get(server, f"{folder}/e")
        with pytest.raises(http.client.IncompleteRead):
            response.read()
    finally:
        server.close()


def test_a_held_stream_stays_open_until_the_client_leaves(tmp_path):
    resources = {
        "e": {
            "content_type": "text/event-stream",
            "text": "data: a\n\n",
            "parts": [[50, "data: b\n\n"]],
            "hold_ms": 5000,
        }
    }
    server, folder = served(tmp_path, resources)
    before = threading.active_count()
    parts = urlsplit(server.origin)
    sock = socket.create_connection((parts.hostname, parts.port), timeout=5)
    try:
        sock.sendall(f"GET {folder}/e HTTP/1.1\r\nHost: x\r\n\r\n".encode())
        data = b""
        while not data.endswith(b"data: b\n\n"):
            data += sock.recv(4096)
        assert b"Content-Length" not in data
        sock.settimeout(0.3)
        with pytest.raises(TimeoutError):
            sock.recv(1)
        sock.close()
        # The server notices that the client left: its thread ends.
        wait_for(lambda: threading.active_count() <= before)
    finally:
        start = time.monotonic()
        server.close()
        assert time.monotonic() - start < 3


def test_a_held_stream_ends_at_its_time(tmp_path):
    server, folder = served(tmp_path, {"e": {"text": "a", "hold_ms": 200}})
    try:
        start = time.monotonic()
        connection, response = http_get(server, f"{folder}/e")
        assert response.read() == b"a"
        assert 0.19 < time.monotonic() - start < 3
        connection.close()
    finally:
        server.close()


# --- Chromium ---------------------------------------------------------------

SOCKET_CASE = {
    "name": "talk",
    "javascript": True,
    "http": True,
    "html": (
        "<!DOCTYPE html><script>window.log = []; window.ws = new WebSocket('echo', ['a', 'b']);"
        "ws.onopen = () => { log.push(['open', ws.protocol]); ws.send('hi'); };"
        "ws.onmessage = e => { log.push(['message', e.data]); ws.close(4000, 'bye'); };"
        "ws.onclose = e => log.push(['close', e.code, e.reason, e.wasClean]);</script>"
    ),
    "resources": {
        "echo": {"socket": {"protocol": "last", "actions": [{"echo": True}]}},
        "events": {
            "content_type": "text/event-stream",
            "answers": [{"text": "retry: 50\nid: 5\ndata: one\n\n"}, {"text": "data: two\n\n"}],
        },
    },
    "measure": [
        {
            "js": "new Promise(r => { const t = setInterval(() => {"
            " if (log.length > 2) { clearInterval(t); r(log); } }, 20); })"
        },
        {
            "js": "new Promise(r => { const es = new EventSource('events'); const got = [];"
            " es.onmessage = e => { got.push([e.data, e.lastEventId]);"
            " if (got.length === 2) { es.close(); r(got); } }; })"
        },
        {
            "js": "fetch('__log').then(r => r.json()).then(l => l.map(e => [e.path,"
            " e.headers['last-event-id'] ?? null, e.socket ? e.socket.protocols : null,"
            " e.socket ? e.socket.frames.map(f => f.op) : null]))"
        },
    ],
}


@pytest.mark.usefixtures("chromium")
def test_a_socket_and_an_event_stream_in_chromium(tmp_path):
    (case,) = parse_cases(json.dumps({"cases": [SOCKET_CASE]}))
    (result,) = asyncio.run(
        in_chromium(lambda page, directory: _probe_all([case], None, 1.0, page, directory))
    )
    values = [row.data["value"] for row in result.rows]
    assert values[0] == [["open", "b"], ["message", "hi"], ["close", 4000, "bye", True]]
    assert values[1] == [["one", "5"], ["two", "5"]]
    log = sorted(values[2], key=lambda e: e[0])
    assert log[0] == ["echo", None, ["a", "b"], ["text", "close"]]
    assert [e[:2] for e in log[1:]] == [["events", None], ["events", "5"]]


def test_the_committed_probe_files_parse():
    for name in ("websocket", "event-source", "broadcast-channel"):
        cases = read_cases(PROBES / f"{name}.json")
        assert len(cases) >= 10
        assert len({case.name for case in cases}) == len(cases)
