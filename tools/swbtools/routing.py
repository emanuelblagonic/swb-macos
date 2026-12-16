"""Request interception: serve responses from a fixture, or fetch them from
the network and record them.

This uses the Chrome DevTools Protocol `Fetch` domain directly, not
Playwright's `page.route`. Playwright calls a route handler only for the
first URL of a redirect chain; the browser then fetches the redirect target
from the network without interception. With `Fetch`, every hop of a chain
pauses, so each hop is recorded and replayed like any other response.
<https://chromedevtools.github.io/devtools-protocol/tot/Fetch/>
"""

import asyncio
import base64
import logging
import re
import time
from collections.abc import Sequence
from dataclasses import dataclass
from typing import Any

from playwright.async_api import BrowserContext, CDPSession, Error, Page

from swbtools.manifest import Entry, Fixture

log = logging.getLogger(__name__)

# Added to every served response whose request has no `Origin` header. The
# fixture does not store CORS headers, so without this Chromium would block
# cross-origin fonts and other CORS requests in replay. A request with an
# `Origin` header (a CORS-mode request) gets `cors_headers` instead.
EXTRA_HEADERS = (("access-control-allow-origin", "*"),)

# Request headers that are not forwarded when Chromium's requests are
# fetched from the network. The fetcher sets its own encoding (and decodes
# the body) and length.
_DROPPED_REQUEST_HEADERS = {"accept-encoding", "content-length", "host"}


def header_value(headers: dict[str, str], name: str) -> str | None:
    """Returns the value of a request header (CDP gives a dict with the
    case of the sender), or None."""
    lowered = name.lower()
    for key, value in headers.items():
        if key.lower() == lowered:
            return value
    return None


def cors_headers(origin: str | None, entry: Entry) -> tuple[tuple[str, str], ...]:
    """The CORS headers for a served response (ADR 0028 section 12). With
    the request's `Origin`: that origin, credentials allowed, `Vary: Origin`
    and the names of the stored headers as exposed headers. Without it: `*`."""
    if origin is None:
        return EXTRA_HEADERS
    headers = [
        ("access-control-allow-origin", origin),
        ("access-control-allow-credentials", "true"),
        ("vary", "Origin"),
    ]
    if entry.headers:
        names = ", ".join(name for name, _ in entry.headers)
        headers.append(("access-control-expose-headers", names))
    return tuple(headers)


def served_headers(entry: Entry, origin: str | None = None) -> list[dict[str, str]]:
    """The headers that Chromium gets for a fixture entry: the stored headers
    and the CORS headers for a request with the given `Origin`, in CDP
    form."""
    extra = cors_headers(origin, entry)
    # The tool owns the CORS headers. A fixture that stores some (the local
    # craigslist-search fixture has two, added by hand) would otherwise give
    # `Access-Control-Allow-Origin` twice, which Chromium rejects.
    stored = [(n, v) for n, v in entry.headers if not n.lower().startswith("access-control-")]
    return [{"name": name, "value": value} for name, value in (*stored, *extra)]


def is_preflight(request: dict[str, Any]) -> bool:
    """True for a CORS preflight request: `OPTIONS` with
    `Access-Control-Request-Method`."""
    headers = request.get("headers", {})
    return (
        request["method"] == "OPTIONS"
        and header_value(headers, "access-control-request-method") is not None
    )


def preflight_headers(request: dict[str, Any]) -> list[dict[str, str]]:
    """The headers of the permissive answer to a preflight: the requested
    origin, method and headers are allowed, with credentials."""
    headers = request.get("headers", {})
    origin = header_value(headers, "origin") or "*"
    answer = [
        ("access-control-allow-origin", origin),
        ("access-control-allow-credentials", "true"),
        ("access-control-allow-methods", header_value(headers, "access-control-request-method")),
        ("access-control-allow-headers", header_value(headers, "access-control-request-headers")),
        ("vary", "Origin"),
    ]
    return [{"name": name, "value": value} for name, value in answer if value]


def _is_http(url: str) -> bool:
    return url.startswith(("http://", "https://"))


def request_body_of(request: dict[str, Any]) -> bytes | None:
    """The body of a paused request as bytes, or None for a request without
    a body or with an empty one (as swb's recorder). CDP gives the bytes in
    `postDataEntries` (base64) and, for a text body, also in `postData`."""
    entries = request.get("postDataEntries")
    if isinstance(entries, list) and entries:
        body = b"".join(
            base64.b64decode(entry.get("bytes", "")) for entry in entries if isinstance(entry, dict)
        )
    else:
        data = request.get("postData")
        body = data.encode("utf-8") if isinstance(data, str) else b""
    return body or None


class Interceptor:
    """Pauses every request of a page and hands it to `handle`."""

    def __init__(self, fixture: Fixture) -> None:
        self.fixture = fixture
        self._tasks: set[asyncio.Task[None]] = set()
        self._session: CDPSession | None = None

    async def attach(self, context: BrowserContext, page: Page) -> None:
        """Starts interception. Call it before the first navigation."""
        session = await context.new_cdp_session(page)
        self._session = session
        session.on("Fetch.requestPaused", self._on_paused)
        await session.send("Fetch.enable", {"patterns": [{"urlPattern": "*"}]})

    def _on_paused(self, event: dict[str, Any]) -> None:
        task = asyncio.create_task(self._run(event))
        self._tasks.add(task)
        task.add_done_callback(self._tasks.discard)

    async def _run(self, event: dict[str, Any]) -> None:
        try:
            request = event["request"]
            if _is_http(request["url"]) and is_preflight(request):
                # The fixtures store no preflights, and a preflight never
                # goes to the network or into a recording.
                await self.answer_preflight(event)
            else:
                await self.handle(event)
        except Error as error:
            # The page or browser closed while the request was pending.
            log.debug("request %s: %s", event["request"]["url"], error)

    async def handle(self, event: dict[str, Any]) -> None:
        raise NotImplementedError

    async def send(self, method: str, params: dict[str, Any]) -> None:
        assert self._session is not None, "attach() must run before requests pause"
        await self._session.send(method, params)

    async def answer_preflight(self, event: dict[str, Any]) -> None:
        """Answers a CORS preflight locally with 204 and a permissive
        response."""
        log.debug("preflight %s", event["request"]["url"])
        await self.send(
            "Fetch.fulfillRequest",
            {
                "requestId": event["requestId"],
                "responseCode": 204,
                "responseHeaders": preflight_headers(event["request"]),
            },
        )

    async def fulfill(self, event: dict[str, Any], entry: Entry, body: bytes) -> None:
        origin = header_value(event["request"].get("headers", {}), "origin")
        await self.send(
            "Fetch.fulfillRequest",
            {
                "requestId": event["requestId"],
                "responseCode": entry.status,
                "responseHeaders": served_headers(entry, origin),
                "body": base64.b64encode(body).decode("ascii"),
            },
        )

    async def fail(self, event: dict[str, Any]) -> None:
        params = {"requestId": event["requestId"], "errorReason": "Failed"}
        await self.send("Fetch.failRequest", params)

    async def pass_through(self, event: dict[str, Any]) -> None:
        await self.send("Fetch.continueRequest", {"requestId": event["requestId"]})


# The limits that swb's parser (`crates/net/src/slow.rs`) has too: a number
# of a rule is at most a u64, and no answer is later than one hour (a longer
# `delay`, or `delay` plus the time of `rate`, is one hour).
MAX_SLOW_NUMBER = 2**64 - 1
MAX_SLOW_DELAY_MS = 3_600_000


@dataclass(frozen=True)
class SlowRule:
    """A slow replay rule (`replay --slow`, M15 step 1a): the answers to the
    requests whose URL matches `match` (a regular expression searched in the
    URL) are late. The first `after` matching requests are served at once.
    Then the next `count` requests (all the rest when `count` is None) get
    their answer `delay_ms` later, plus `len(body) / rate` seconds
    when `rate` (bytes per second) is set, or never when `stall` is set. The
    answer is one piece (`Fetch.fulfillRequest` cannot stream), so a
    player that measures the bandwidth sees the whole time as the time to
    the first byte and to the last byte."""

    match: re.Pattern[str]
    after: int = 0
    delay_ms: int = 0
    rate: int | None = None
    stall: bool = False
    count: int | None = None

    def delay_for(self, body_length: int) -> float | None:
        """The delay in seconds for an answer of `body_length` bytes; None
        for a stall."""
        if self.stall:
            return None
        seconds = self.delay_ms / 1000
        if self.rate:
            seconds += body_length / self.rate
        return min(seconds, MAX_SLOW_DELAY_MS / 1000)


def parse_slow_rule(text: str) -> SlowRule:
    """Parses `after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`: comma-separated
    `key=value` items; `match` is required and last (its value is the rest of
    the text, so that it can have commas). `stall` has no value. Raises
    `ValueError` for anything else."""
    head, sep, pattern = text.partition("match=")
    if not sep or not pattern:
        raise ValueError(f"--slow {text!r}: match=REGEX is required (and last)")
    values: dict[str, int] = {}
    stall = False
    for item in (part.strip() for part in head.split(",")):
        if not item:
            continue
        if item == "stall":
            stall = True
            continue
        key, eq, value = item.partition("=")
        # ASCII digits only and at most a u64, as swb's parser reads them
        # (`isdigit` also takes other scripts' digits and superscripts).
        if (
            key not in ("after", "count", "delay", "rate")
            or not eq
            or not (value.isascii() and value.isdigit())
            # The length test keeps `int` from a text of thousands of digits.
            or len(value.lstrip("0")) > len(str(MAX_SLOW_NUMBER))
            or int(value) > MAX_SLOW_NUMBER
        ):
            raise ValueError(
                f"--slow {text!r}: bad item {item!r} "
                "(after=N, count=N, delay=MS, rate=BYTES, stall)"
            )
        values[key] = int(value)
    if values.get("rate") == 0:
        raise ValueError(f"--slow {text!r}: rate must be above 0")
    try:
        regex = re.compile(pattern)
    except re.error as error:
        raise ValueError(f"--slow {text!r}: bad regular expression: {error}") from error
    return SlowRule(
        regex,
        values.get("after", 0),
        min(values.get("delay", 0), MAX_SLOW_DELAY_MS),
        values.get("rate"),
        stall,
        values.get("count"),
    )


def parse_live_route(text: str) -> tuple[re.Pattern[str], str]:
    """Parses `REGEX=URL` of `--live-route` (and the global `--js-route`): the URL starts at
    the first `=http`. Raises `ValueError` for a text without it or a bad expression."""
    pattern, sep, rest = text.partition("=http")
    if not sep or not pattern:
        raise ValueError(f"--live-route {text!r}: expected REGEX=http://HOST:PORT/PATH")
    try:
        return re.compile(pattern), "http" + rest
    except re.error as error:
        raise ValueError(f"--live-route {text!r}: bad regular expression: {error}") from error


class Replayer(Interceptor):
    """Serves every request from the fixture. A URL that is not in it is
    served by a replay pattern of the fixture (`Fixture.lookup`) or fails; the
    failed URLs are in `missing`. With `slow` rules, some answers are late
    (`SlowRule`); `served` has one `(seconds since the replayer was made,
    URL, delay in seconds or None)` per answer. With `routes` (`replay
    --live-route`, M16 step 1b), a request whose URL matches a pattern goes to
    the target URL instead (a local live server; the page does not see it),
    and the URL is in `routed`."""

    def __init__(
        self,
        fixture: Fixture,
        slow: tuple[SlowRule, ...] = (),
        routes: tuple[tuple[re.Pattern[str], str], ...] = (),
    ) -> None:
        super().__init__(fixture)
        self.missing: list[str] = []
        self.routes = routes
        self.routed: list[tuple[float, str, str]] = []
        """`(seconds since the replayer was made, URL, target)` per routed request."""
        self.slow = slow
        self.served: list[tuple[float, str, float | None]] = []
        self._matched = [0] * len(slow)
        self._start = time.monotonic()

    def _slow_delay(self, url: str, body_length: int) -> tuple[bool, float | None]:
        """(late, delay): whether a rule makes this answer late, and by how
        many seconds (None: for ever). The first rule that matches counts the
        request."""
        for number, rule in enumerate(self.slow):
            if rule.match.search(url) is None:
                continue
            self._matched[number] += 1
            late_number = self._matched[number] - rule.after
            if late_number <= 0 or (rule.count is not None and late_number > rule.count):
                return False, 0.0
            return True, rule.delay_for(body_length)
        return False, 0.0

    async def handle(self, event: dict[str, Any]) -> None:
        request = event["request"]
        url, method = request["url"], request["method"]
        if not _is_http(url):
            await self.pass_through(event)
            return
        target = next((to for pattern, to in self.routes if pattern.search(url)), None)
        if target is not None:
            self.routed.append((round(time.monotonic() - self._start, 3), url, target))
            log.info("routed %s %s to %s", method, url, target)
            await self.send(
                "Fetch.continueRequest", {"requestId": event["requestId"], "url": target}
            )
            return
        entry = self.fixture.lookup(url, method, request_body_of(request))
        if entry is None:
            log.warning("not in fixture: %s %s", method, url)
            self.missing.append(url)
            await self.fail(event)
            return
        body = self.fixture.read_body(entry)
        late, delay = self._slow_delay(url, len(body))
        self.served.append((round(time.monotonic() - self._start, 3), url, delay if late else 0.0))
        if late:
            log.info(
                "slow %s %s: %s", method, url, "stalled" if delay is None else f"{delay:.2f} s"
            )
            if delay is None:
                await asyncio.Event().wait()  # never set: until the page closes
            else:
                await asyncio.sleep(delay)
        else:
            log.info("served %s %s", method, url)
        await self.fulfill(event, entry, body)


class Recorder(Interceptor):
    """Fetches every request from the network, records the response in the
    fixture and passes it to the page.

    Redirects are not followed by the fetch: each hop is recorded and given
    to the page, which then requests the next URL. With `replay_known`,
    requests whose URL is already in the fixture are served from it. With
    `reuse_get`, a `GET` whose URL got a 2xx response earlier in this
    capture is served from that response and not fetched again: the fixture
    keeps one response per URL, and a page that moves over a map asks for
    the same tiles again (the browser cache does not help, because the
    served responses have no cache headers). A server's usage policy for
    tiles asks for that.

    Chromium gets the same headers as in replay (`served_headers`), so the
    capture and the replay see the same responses.

    With `block_writes`, a request with a method other than `GET`, `HEAD`
    and `OPTIONS` fails without a fetch: for a page that sends scores or
    records to a live server (`capture --no-writes`). `allow_writes` (regular
    expressions, `--allow-write`) names the writes that still go through: a
    request whose `METHOD URL` matches one (`re.search`) is fetched and
    recorded as usual, for a page whose reads are `POST` requests (a query
    service that answers with the data and stores nothing).
    """

    def __init__(
        self,
        fixture: Fixture,
        context: BrowserContext,
        replay_known: bool,
        max_responses: int | None = None,
        reuse_get: bool = False,
        block_writes: bool = False,
        allow_writes: Sequence[str] = (),
    ) -> None:
        super().__init__(fixture)
        self.context = context
        self.replay_known = replay_known
        self.max_responses = max_responses
        self.reuse_get = reuse_get
        self.block_writes = block_writes
        self.allow_writes = [re.compile(pattern) for pattern in allow_writes]
        self.blocked: list[str] = []
        """`METHOD URL` of the requests that `block_writes` failed."""
        self.reused = 0
        self._reusable: dict[str, Entry] = {}
        self.recorded: list[str] = []
        self.failed: list[str] = []
        self.refused: list[str] = []
        self.statuses: list[tuple[int, str, str]] = []
        """(status, method, URL) of each recorded response."""
        self._fetches = 0

    async def handle(self, event: dict[str, Any]) -> None:
        request = event["request"]
        url, method = request["url"], request["method"]
        if not _is_http(url):
            await self.pass_through(event)
            return
        if self.replay_known:
            entry = self.fixture.get(url, method, request_body_of(request))
            if entry is not None:
                await self.fulfill(event, entry, self.fixture.read_body(entry))
                return
        if (
            self.block_writes
            and method not in ("GET", "HEAD", "OPTIONS")
            and not any(pattern.search(f"{method} {url}") for pattern in self.allow_writes)
        ):
            # Never reaches the live server: no record, no entry in the fixture.
            log.warning("blocked %s %s", method, url)
            self.blocked.append(f"{method} {url}")
            await self.fail(event)
            return
        reusable = self._reusable.get(url) if self.reuse_get and method == "GET" else None
        if reusable is not None:
            self.reused += 1
            await self.fulfill(event, reusable, self.fixture.read_body(reusable))
            return
        headers = {
            name: value
            for name, value in request.get("headers", {}).items()
            if name.lower() not in _DROPPED_REQUEST_HEADERS
        }
        # Bytes, not a string: Playwright encodes a string body again as JSON
        # when the request's `Content-Type` is `application/json` (YouTube's
        # queries then got "Root element must be a message", status 400).
        body = request_body_of(request)
        fetched = await self._fetch(url, method, headers, body)
        if fetched is None:
            await self.fail(event)
            return
        entry, body = fetched
        await self.fulfill(event, entry, body)

    async def fetch_record(self, url: str, method: str, headers: dict[str, str]) -> Entry | None:
        """Fetches `url` from the network, records the response and returns
        its entry (None if the fetch failed or the limit refused it). It is
        for a capture that fetches URLs that the page did not request (the
        URIs of HLS playlists, `capture --hls-all`)."""
        fetched = await self._fetch(url, method, headers, None)
        return None if fetched is None else fetched[0]

    async def _fetch(
        self,
        url: str,
        method: str,
        headers: dict[str, str],
        post_data: bytes | None,
    ) -> tuple[Entry, bytes] | None:
        """The fetch and the record of `handle`. None: refused or failed."""
        if self.max_responses is not None and self._fetches >= self.max_responses:
            if not self.refused:
                log.warning("limit of %d responses reached: new requests fail", self.max_responses)
            self.refused.append(url)
            return None
        self._fetches += 1
        try:
            response = await self.context.request.fetch(
                url,
                method=method,
                headers=headers,
                data=post_data,
                max_redirects=0,
                fail_on_status_code=False,
                timeout=60_000,
            )
            body = await response.body()
        except Error as error:
            log.warning("fetch failed: %s %s: %s", method, url, error)
            self.failed.append(url)
            return None
        pairs = [(header["name"], header["value"]) for header in response.headers_array]
        entry = self.fixture.record(method, url, response.status, pairs, body, post_data)
        if self.reuse_get and method == "GET" and 200 <= response.status < 300:
            self._reusable[url] = entry
        self.recorded.append(entry.url)
        self.statuses.append((response.status, method, entry.url))
        log.info("%d %s %s (%d bytes)", response.status, method, url, len(body))
        return entry, body
