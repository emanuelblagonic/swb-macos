"""The `Referer` header, the referrer policy and the refresh of pages (M25 step 1, ADR 0064):
a page that refreshes itself without a delay, two pages that refresh each other (by the header
and by `meta`), a `Refresh` header with values that a server can send (huge, negative,
malformed, a URL of 100 KB in a frame, a scheme that a page may not load), thousands of
subresources of a page with a `Referrer-Policy` header, and a referrer longer than 4096 bytes.
They run against the local server of the mode `refresh` (`serve_refresh` below, which
`hostile.StallServer` calls); the page of the case sends the browser there, because a `file:`
page has no origin to refresh from."""

import socketserver
import urllib.parse

from swbtools.hostile_cases.core import Page, case, doc, real_run, virtual_run

SERVER = "http://127.0.0.1:__PORT__"
LOOP_LOG = "refreshed 64 times"


def serve_refresh(handler: socketserver.StreamRequestHandler, request: list[str]) -> None:
    """The answers of the mode `refresh` (M25 step 1, ADR 0064): pages that refresh
    themselves or each other, a `Refresh` header with the value of the path
    (`/header/VALUE`, percent-encoded), a page with a `Referrer-Policy` header and
    thousands of subresources (`/policy`, `/i/N`), and a page with a very long URL that
    has one image (`/long/...`). `/self`, `/ping` and `/pong` refresh through the header
    without a delay, `/meta-self`, `/meta-ping` and `/meta-pong` through `meta`."""
    path = request[0].split(" ")[1] if request else ""
    headers = ["Content-Type: text/html"]
    body = "<p>refresh</p>"
    if path == "/self":
        headers.append("Refresh: 0;url=/self")
    elif path in ("/ping", "/pong"):
        headers.append(f"Refresh: 0;url={'/pong' if path == '/ping' else '/ping'}")
    elif path.startswith("/meta-"):
        target = {"/meta-ping": "/meta-pong", "/meta-pong": "/meta-ping"}.get(path, path)
        body = f"<meta http-equiv=refresh content='0;url={target}'><p>meta</p>"
    elif path.startswith("/header/"):
        headers.append("Refresh: " + urllib.parse.unquote(path.removeprefix("/header/")))
    elif path == "/policy":
        headers.append("Referrer-Policy: unsafe-url")
        body = "".join(f"<img src=/i/{n}>" for n in range(3000))
        body += "".join(f"<script src=/s/{n}></script>" for n in range(1000))
    elif path.startswith("/long/"):
        body = "<img src=/i/long>"
    elif path.startswith(("/i/", "/s/")):
        headers[0] = (
            "Content-Type: image/png" if path.startswith("/i/") else "Content-Type: text/javascript"
        )
        body = ""
    head = "HTTP/1.1 200 OK\r\n" + "\r\n".join(headers)
    head += f"\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n"
    handler.wfile.write(head.encode("latin-1", "replace") + body.encode())


def go(path: str) -> Page:
    """A page that sends the browser to `path` of the local server."""
    return Page(doc(f"<p>start</p><script>location.href = '{SERVER}{path}'</script>"))


@case(
    "A page that refreshes itself without a delay, by the header `Refresh: 0;url=/self`, "
    "in real time: the refreshes of a page are limited to 64 in 10 s of page time, as the "
    "navigations of a frame are, so the run ends (ADR 0064)",
    time_limit_s=15,
    swb_args=real_run(4000),
    server="refresh",
    expect_log=LOOP_LOG,
)
def refresh_zero_to_itself_header() -> Page:
    return go("/self")


@case(
    "The same on the virtual clock, where the page time stands still: the limit is what "
    "ends the loop (without it the settle would never end)",
    time_limit_s=15,
    swb_args=virtual_run(30000),
    server="refresh",
    expect_log=LOOP_LOG,
)
def refresh_zero_to_itself_virtual() -> Page:
    return go("/self")


@case(
    "A page that refreshes itself by `<meta http-equiv=refresh content='0;url=/meta-self'>`",
    time_limit_s=15,
    swb_args=real_run(4000),
    server="refresh",
    expect_log=LOOP_LOG,
)
def refresh_zero_to_itself_meta() -> Page:
    return go("/meta-self")


@case(
    "Two pages that refresh each other without a delay by the header, on the virtual clock",
    time_limit_s=15,
    swb_args=virtual_run(30000),
    server="refresh",
    expect_log=LOOP_LOG,
)
def refresh_two_pages_header() -> Page:
    return go("/ping")


@case(
    "Two pages that refresh each other without a delay by `meta`, in real time",
    time_limit_s=15,
    swb_args=real_run(4000),
    server="refresh",
    expect_log=LOOP_LOG,
)
def refresh_two_pages_meta() -> Page:
    return go("/meta-ping")


_HEADER_VALUES = (
    "99999999999999999999999999999999999999;url=/x",
    "-1;url=/x",
    "-0;url=/x",
    "abc",
    "",
    ";;;;",
    "0;url=",
    "0;url=http://[::1",
    "1e999;url=/x",
    "0;url=javascript:void(0)",
    "0;url=data:text/html,x",
    "0;url=file:///etc/passwd",
    "0;url=about:blank",
    "0;url=" + "a" * 100_000,
    "0;url='" + "b" * 50_000,
    "0; url = /x" + " " * 10_000,
)


@case(
    "Sixteen frames, each with a `Refresh` header of a value that a server can send: a huge "
    "delay, a negative one, junk, an empty URL, an unclosed host, 100 KB of URL, schemes that "
    "a page may not load; none panics, and none makes the page wait",
    time_limit_s=10,
    swb_args=real_run(3000),
    server="refresh",
)
def refresh_header_values_in_frames() -> Page:
    frames = "".join(
        f"<iframe src='{SERVER}/header/{urllib.parse.quote(value, safe='')}'></iframe>"
        for value in _HEADER_VALUES
    )
    return Page(doc(frames))


@case(
    "A page whose own `Refresh` header has a URL of 60,000 bytes (close to the 65,534 that the "
    "HTTP library takes) and a delay of 0 s: the page loads a URL that does not exist",
    time_limit_s=10,
    swb_args=real_run(3000),
    server="refresh",
)
def refresh_header_values_at_the_top() -> Page:
    value = urllib.parse.quote("0;url=" + "a" * 60_000, safe="")
    return go(f"/header/{value}")


@case(
    "A page with a `Referrer-Policy: unsafe-url` header and 3,000 images and 1,000 scripts "
    "to the same server: each request carries the URL of the page; the policy is read once "
    "(ADR 0064)",
    time_limit_s=20,
    rss_limit_mib=1100,
    swb_args=real_run(4000),
    server="refresh",
)
def referrer_policy_header_and_thousands_of_subresources() -> Page:
    return go("/policy")


@case(
    "A page whose URL is 60,000 bytes long, with an image: the referrer is longer than "
    '4096 bytes, so the request carries the origin only (Referrer Policy, "determine '
    "request's referrer\"); no limit of swb is hit",
    time_limit_s=10,
    swb_args=real_run(3000),
    server="refresh",
)
def referrer_longer_than_4096_bytes() -> Page:
    return go("/long/" + "a" * 60_000)
