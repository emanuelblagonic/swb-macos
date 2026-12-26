"""Tests of the live routes of the probe tool (M16 step 1b): the case file's `live`
key, the case server that serves a file as a live stream, the `js_timeout_s` key, the
shared page script `tools/probes/live-audio.js` and the committed case file in
Chromium (a short run)."""

import asyncio
import http.client
import json
import socket
import threading
from pathlib import Path
from urllib.parse import urlsplit

import pytest
from conftest import read_response

from swbtools import paths
from swbtools.browser import in_chromium
from swbtools.live_stream import Plan
from swbtools.probe import _probe_all
from swbtools.probe_cases import Case, LiveRoute, ProbeError, Query, parse_cases, read_cases
from swbtools.probe_server import CaseServer, serve_case

PROBES = paths.repo_root() / "tools" / "probes"
KB = 1024


def case_json(**overrides: object) -> str:
    case = {"name": "a", "html": "<p>x", "measure": [{"js": "1"}], "http": True}
    case.update(overrides)
    return json.dumps({"cases": [case]})


def test_parse_live_routes() -> None:
    (case,) = parse_cases(
        case_json(
            live={
                "s.mp3": {
                    "file": "fixtures/media/live-mp3.mp3",
                    "burst_s": 5,
                    "bit_rate": 12000,
                    "content_type": "audio/mpeg",
                    "plan": {
                        "burst": False,
                        "initial_s": 2,
                        "rate": 0.5,
                        "pauses": [[10, 5], [20, 1.5]],
                        "catch_up": True,
                        "loop": True,
                        "close_at": 30,
                        "reset": True,
                        "silent": False,
                    },
                },
                "t.aac": {"file": "fixtures/media/live-aac.aac"},
            },
            js_timeout_s=200,
        )
    )
    first, second = case.live
    assert first.name == "s.mp3" and first.file == paths.repo_root() / "fixtures/media/live-mp3.mp3"
    assert (first.burst_s, first.bit_rate, first.content_type) == (5.0, 12000, "audio/mpeg")
    assert first.plan == Plan(
        burst=False,
        initial_s=2,
        rate=0.5,
        pauses=((10.0, 5.0), (20.0, 1.5)),
        catch_up=True,
        loop=True,
        close_at=30,
        reset=True,
    )
    assert second.burst_s == 20.0 and second.plan == Plan() and second.bit_rate is None
    assert case.js_timeout_s == 200
    (plain,) = parse_cases(case_json())
    assert plain.live == () and plain.js_timeout_s is None


def test_parse_live_forms() -> None:
    (case,) = parse_cases(
        case_json(
            live={
                "a.mp3": {
                    "file": "x.mp3",
                    "form": "icy",
                    "content_type": "",
                    "length": 2147483647,
                    "accept_ranges": "bytes",
                },
                "b.mp3": {"file": "x.mp3", "length": "real"},
                "c.mp3": {"file": "x.mp3"},
            }
        )
    )
    first, second, third = case.live
    assert (first.form, first.content_type, first.length, first.accept_ranges) == (
        "icy",
        "",
        2147483647,
        "bytes",
    )
    assert second.length == "real" and second.form == "http10"
    assert (third.form, third.length, third.accept_ranges) == ("http10", None, None)


def test_the_case_server_serves_a_form(tmp_path: Path) -> None:
    route = LiveRoute(
        "live.mp3",
        small_stream(tmp_path),
        0.5,
        20000.0,
        "",
        Plan(rate=4),
        form="icy",
        length=54000000,
    )
    case = Case("c", "<p>x", (400, 300), (), http=True, live=(route,))
    server = CaseServer(tmp_path)
    try:
        _page, url = serve_case(case, 1, tmp_path, server)
        head, body = get_all(url.rsplit("/", 1)[0], "/case-1/live.mp3")
    finally:
        server.close()
    lines = head.decode("latin-1").split("\r\n")
    assert lines[0] == "ICY 200 OK" and "icy-name:swb test stream" in lines
    assert "Content-Length:54000000" in lines  # a length that the stream does not reach
    assert not any(line.lower().startswith("content-type") for line in lines)
    assert len(body) == 20 * KB


def test_parse_rejects_bad_live_routes() -> None:
    good = {"file": "x.mp3"}
    for bad in (
        {"live": {"s.mp3": good}, "http": False},  # live needs http
        {"live": {"a/b.mp3": good}},
        {"live": {"s.mp3": {}}},
        {"live": {"s.mp3": {"file": "x", "nope": 1}}},
        {"live": {"s.mp3": {"file": "x", "burst_s": -1}}},
        {"live": {"s.mp3": {"file": "x", "bit_rate": 0}}},
        {"live": {"s.mp3": {"file": "x", "content_type": 3}}},
        {"live": {"s.mp3": {"file": "x", "plan": {"speed": 2}}}},
        {"live": {"s.mp3": {"file": "x", "plan": {"rate": 0}}}},
        {"live": {"s.mp3": {"file": "x", "plan": {"burst": "yes"}}}},
        {"live": {"s.mp3": {"file": "x", "plan": {"pauses": [[1]]}}}},
        {"live": {"s.mp3": {"file": "x", "plan": {"close_at": True}}}},
        {"live": {"s.mp3": {"file": "x", "form": "ftp"}}},
        {"live": {"s.mp3": {"file": "x", "length": "huge"}}},
        {"live": {"s.mp3": {"file": "x", "length": -1}}},
        {"live": {"s.mp3": {"file": "x", "length": True}}},
        {"live": {"s.mp3": {"file": "x", "accept_ranges": 3}}},
        {"live": []},
        {"js_timeout_s": 0},
        {"js_timeout_s": "9"},
    ):
        with pytest.raises(ProbeError):
            parse_cases(case_json(**bad))


def small_stream(tmp_path: Path) -> Path:
    path = tmp_path / "s.mp3"
    path.write_bytes(bytes(i % 251 for i in range(20 * KB)))
    return path


def get_all(origin: str, path: str) -> tuple[bytes, bytes]:
    """The head and the body of a response that has no length: read to the close."""
    request = f"GET {path} HTTP/1.1\r\nHost: x\r\nRange: bytes=0-\r\n\r\n".encode()
    data, _ = read_response(urlsplit(origin).port or 0, request, timeout=20)
    head, _, body = data.partition(b"\r\n\r\n")
    return head, body


def get_log(origin: str, folder: str) -> list[dict]:
    parts = urlsplit(origin)
    connection = http.client.HTTPConnection(parts.hostname, parts.port)
    connection.request("GET", f"/{folder}/__log")
    log = json.loads(connection.getresponse().read())
    connection.close()
    return log


def test_case_server_serves_a_file_as_a_live_stream(tmp_path: Path) -> None:
    route = LiveRoute("live.mp3", small_stream(tmp_path), 0.5, 20000.0, None, Plan(rate=4))
    case = Case("c", "<p>x", (400, 300), (), http=True, live=(route,))
    server = CaseServer(tmp_path)
    try:
        serve_case(case, 1, tmp_path, server)
        head, body = get_all(server.origin, "/case-1/live.mp3")
        assert head.startswith(b"HTTP/1.0 200 OK")
        assert b"Content-Type: audio/mpeg" in head and b"Content-Length" not in head
        assert body == bytes(i % 251 for i in range(20 * KB))
        (entry,) = get_log(server.origin, "case-1")
        assert entry["path"] == "live.mp3" and entry["headers"]["range"] == "bytes=0-"
        assert (entry["status"], entry["sent"], entry["late"]) == (200, 20 * KB, [])
        assert entry["closed_by"] == "end" and entry["sends"] >= 2
        assert 1_700_000_000_000 < entry["at_ms"] < 4_000_000_000_000
        # `seconds` stops when the answer ends.
        first = entry["seconds"]
        threading.Event().wait(0.3)
        (again,) = get_log(server.origin, "case-1")
        assert again["seconds"] == first and 0 < first < 5
    finally:
        server.close()


def test_the_log_shows_a_running_stream_and_a_client_that_leaves(tmp_path: Path) -> None:
    route = LiveRoute("live.mp3", small_stream(tmp_path), 0.0, 4000.0, None, Plan(silent=True))
    case = Case("c", "<p>x", (400, 300), (), http=True, live=(route,))
    server = CaseServer(tmp_path)
    try:
        serve_case(case, 1, tmp_path, server)
        parts = urlsplit(server.origin)
        sock = socket.create_connection((parts.hostname, parts.port), timeout=20)
        sock.sendall(b"GET /case-1/live.mp3 HTTP/1.1\r\nHost: x\r\n\r\n")
        head = sock.recv(4096)
        assert head.startswith(b"HTTP/1.0 200 OK")
        (entry,) = get_log(server.origin, "case-1")
        assert (entry["sent"], entry["closed_by"]) == (0, "")  # silent, still open
        sock.close()
        for _ in range(100):
            (entry,) = get_log(server.origin, "case-1")
            if entry["closed_by"]:
                break
            threading.Event().wait(0.05)
        assert entry["closed_by"] == "client"
    finally:
        server.close()


def test_a_bad_live_file_is_a_probe_error(tmp_path: Path) -> None:
    route = LiveRoute("live.mp3", tmp_path / "missing.mp3", 1.0, 1000.0)
    case = Case("c", "<p>x", (400, 300), (), http=True, live=(route,))
    server = CaseServer(tmp_path)
    try:
        with pytest.raises(ProbeError):
            serve_case(case, 1, tmp_path, server)
    finally:
        server.close()


def test_the_committed_case_file_parses_and_uses_the_shared_script() -> None:
    cases = read_cases(PROBES / "live-audio.json")
    names = [case.name for case in cases]
    assert len(names) == len(set(names)) and "burst" in names and "silent-after-head" in names
    script = PROBES / "live-audio.js"
    assert script.is_file()
    for case in cases:
        assert case.http and case.javascript and case.js_timeout_s
        assert [name for name, _ in case.files] == ["live-audio.js"]
        assert case.files[0][1] == script
        # At most five streams: Chromium's limit of six connections to a host leaves one
        # for the log (`loadedmetadata-threshold` has five).
        assert 1 <= len(case.live) <= 5
        for route in case.live:
            assert route.file.is_file() and route.file.stat().st_size < 1_000_000


def test_the_committed_forms_file_parses_and_covers_every_form() -> None:
    cases = read_cases(PROBES / "live-forms.json")
    names = [case.name for case in cases]
    assert len(names) == len(set(names)) and len(names) >= 30
    for case in cases:
        assert case.http and case.javascript and case.js_timeout_s
        assert [name for name, _ in case.files] == ["live-audio.js"]
        (route,) = case.live
        assert route.file.is_file()
    forms = {case.live[0].form for case in cases}
    assert forms == {"http10", "icy", "icy-lf", "icecast2", "chunked", "close11"}
    types = {case.live[0].content_type for case in cases}
    for kind in (
        "audio/mp3",
        "audio/aacp",
        "audio/x-aac",
        "application/octet-stream",
        "",
        "text/html",
    ):
        assert kind in types, kind
    lengths = {case.live[0].length for case in cases}
    assert {2147483647, 54000000, "real"} <= lengths
    assert any(case.live[0].accept_ranges == "bytes" for case in cases)
    # The redirects: a resource that answers with `Location`, to the same and to the other origin.
    redirects = [case for case in cases if case.name.startswith("redirect-")]
    assert len(redirects) == 4
    targets = {
        resource.headers[0][1].split("/", 1)[0] for case in redirects for resource in case.resources
    }
    assert targets == {"$ORIGIN", "$OTHER"}
    assert {resource.status for case in redirects for resource in case.resources} == {301, 302}


def test_a_short_live_case_runs_in_chromium(tmp_path: Path) -> None:
    """The page script, the live route and the marks, end to end: the element plays a
    4 s stream (fast link), the page reads the marks and the server's log."""
    stream = tmp_path / "s.mp3"
    stream.write_bytes((paths.repo_root() / "fixtures/media/live-mp3.mp3").read_bytes()[:48000])
    route = LiveRoute("live.mp3", stream, 2.0, 12000.0, None, Plan(rate=2))
    html = (
        "<!DOCTYPE html><script src=live-audio.js></script><button id=b>play</button>"
        "<script>liveOnClick('live.mp3')</script>"
    )
    case = Case(
        "short",
        html,
        (400, 200),
        (Query("js", "liveRun(4500)"),),
        files=(("live-audio.js", PROBES / "live-audio.js"),),
        javascript=True,
        steps=({"click": "#b"},),
        http=True,
        live=(route,),
        js_timeout_s=60,
    )
    results = asyncio.run(
        in_chromium(
            lambda page, directory: _probe_all([case], None, 1.0, page, directory, tmp_path)
        )
    )
    (row,) = results[0].rows
    value = row.data["value"]
    marks = value["m"]
    names = [e["e2"] for e in marks["ev"]]
    assert "loadedmetadata" in names and "playing" in names
    assert marks["play"] == "resolved" and marks["t0"] is not None
    assert marks["s"] and set(marks["s"][0]) >= {"ct", "rs", "ns", "p", "e", "d", "b", "sk"}
    (served,) = value["log"]
    assert served["path"] == "live.mp3" and served["range"] == "bytes=0-"
    assert served["sent"] == 48000 and served["closed_by"] == "end"
