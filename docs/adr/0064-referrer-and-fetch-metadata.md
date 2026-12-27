# ADR 0064: The referrer, Fetch Metadata and the refresh of pages

- Status: accepted (M25 step 1)
- Date: 2026-12-26
- Replaces the statements "swb sends no `Referer`" and "swb sends no
  `Sec-Fetch-*` headers" in ADR 0012, ADR 0028 (section 12, `fetch()`) and
  ADR 0031 (section 3 and "Done (feature 14b)"), and "only frame documents
  follow a refresh" in ADR 0031 section 2.

## Context

Until M24, swb sent no `Referer`, `Sec-Fetch-*` or `Upgrade-Insecure-Requests`
header, and only the documents of frames followed `<meta http-equiv=refresh>`.
Sites use these: an icon font that a server serves only to requests with a
`Referer` of its own site, a login that checks `Sec-Fetch-Site`, a server that
answers 400 to a navigation without `Sec-Fetch-*` and `Upgrade-Insecure-Requests`,
and a page that redirects by `meta` or by the header `Refresh`. The owner of the
swb-macos fork (CONTRIBUTORS.md) built the headers and the refresh for macOS
only; this step takes the code, puts it on all systems, and measures every part
against Chromium 148 on Linux (the fork's values are Chrome 159 on macOS).

The reference is `tools/probes/referrer.json` (about 230 cases) with Chromium's
answers in `crates/engine/tests/data/referrer.json` (three equal runs apart from
ports). `crates/automation/tests/referrer_probe.rs` runs every case in swb. The
probe server logs `Referer`, `Sec-Fetch-Dest`, `-Mode`, `-Site`, `-User` and
`Upgrade-Insecure-Requests` of each request (`_LOGGED_HEADERS`); a `.htm` resource
is logged like any other file, while a `.html` request resets the log (the case page).

## Decision

### 1. The value of `Referer`

`swb_net::Request` has a `referrer` (`ReferrerSource`: `Client`, `Nothing` or a
URL) and a `referrer_policy` (`Option<ReferrerPolicy>`). The network layer
computes the header for each hop from the URL of the hop (`referrer_for`, Referrer
Policy "determine request's referrer", the eight policies and the 4096-byte
limit: a longer URL gives the origin). The default policy is
`strict-origin-when-cross-origin`.

- The document or worker that makes the request fills in the client
  (`Initiator::sign`): its URL (without fragment and credentials) and its policy.
  A document with an opaque origin, and a `data:`, `blob:`, `file:` or
  `about:blank` document, has no URL to tell.
- A redirect (`fetch::redirect_request`) first fixes the referrer to what the
  current hop sent, then takes the policy of the response's `Referrer-Policy`
  header. A later hop can reduce the referrer but never bring back what an earlier
  hop took away (Fetch "main fetch" step 8). Measured: cases `referrer-redirect-*`.
- A script cannot set the header: `Referer` is a forbidden request-header name
  (`fetch()`, `XMLHttpRequest`), and the network layer drops it from
  `Request::headers` (`COMPUTED_HEADERS`).
- `document.referrer` is the `Referer` of the last hop of the request that made
  the document (`SentReferrer`, a slot in the request that the fetch fills, as
  `HeadSeen` is for the zoom). A document without a request (`about:blank`,
  `srcdoc`, a document that is not the result of a navigation) keeps the rules
  of `engine/src/referrer.rs` ("Done (feature 14b)" of ADR 0031).

### 2. Where the policy comes from

In the order of the strongest first (measured in Chromium 148):

1. The element: `referrerpolicy` of `img`, `script`, `link`, `iframe`, `a` and
   `area`, and `rel=noreferrer` of `a` and `area`. An invalid or empty value
   counts as none. A `form` has neither: its `rel=noreferrer` and
   `referrerpolicy` change nothing in Chromium 148 (cases
   `referrer-nav-form-noreferrer*`, `referrer-nav-form-referrerpolicy-attr`; the
   HTML specification and the fork name `noreferrer` for forms: a departure
   that follows Chromium).
2. The `fetch()` options `referrer` and `referrerPolicy` (swb's `Request` class
   keeps both; a referrer of another origin, a `data:` URL and an unknown value
   give the client; a URL over 4096 bytes gives the origin; an invalid policy is
   a `TypeError`; `new Request(input, init)` with a non-empty `init` starts from
   the client and the empty policy).
3. `<meta name=referrer>`: the last element with a valid value in tree order
   (names `never`, `always`, `default`, `origin-when-crossorigin` too; ASCII
   case-insensitive). It works in the body and when a script inserts it, applies to
   requests that start after it, and a policy stays when its element goes.
   `<meta http-equiv=referrer-policy>` does nothing (measured).
4. The `Referrer-Policy` response header of the document: the last known token of
   the list of all header lines.
5. The default.

A worker has the policy of its own script's response, not the creator's. The
request for its script, and for a nested worker's script, has the creator's. A
style sheet is a source of its own (section 3).

### 3. Style sheets

The request for a sheet (`<link>`) has the document's policy (and the `referrerpolicy` of the
element). The requests that a sheet makes (a font, an image in `url()`) have the sheet's URL
as referrer and the policy of the sheet's own `Referrer-Policy` header, or the default one
without it: the policy of the document, from `<meta name=referrer>` or its header, does not count
there (cases `referrer-sheet-header-*`). The same holds for the `url()` of an inline `<style>`
and of a `style` attribute: the document's URL and the default policy (cases
`referrer-style-inline-*`). The style engine hands over absolute URLs, so
`engine/src/referrer.rs` (`CssSources`) scans the text of a sheet that arrives for `url()`
tokens and remembers which sheet named each URL (the first sheet that names it; at most
20,000 per document). Chromium gives an `@import` the sheet's policy if the sheet has a header,
else the document's; swb loads no `@import` sheets (backlog), so their requests do not
exist.

### 4. Fetch Metadata

`crates/net/src/fetch_metadata.rs`, for every request whose URL is potentially
trustworthy (`http://127.0.0.1` and `localhost` are: Chromium sends the headers
there; measured):

- `Sec-Fetch-Dest`: the destination (`document`, `iframe`, `image`, `script`,
  `style`, `font`, `worker`, `track`, `video`, `audio`; `empty` for the requests
  of scripts and of other kinds).
- `Sec-Fetch-Mode`: the mode of the request (`navigate`, `cors`, `no-cors`,
  `same-origin`).
- `Sec-Fetch-Site`: `same-origin`, `same-site` or `cross-site`: the farthest of the
  initiator and all hops of the redirect chain (`Request::redirect_distance`);
  `none` for a navigation that the user started (no initiator).
- `Sec-Fetch-User: ?1` for a navigation with a user activation (`user_activated`): the user
  typed the URL, or the document that navigates has a transient activation (a click in the
  last five seconds; measured in the case `fetchmeta-nav-script-late-same`: after 5.5 s the
  header is gone). A link or form that the user used in a frame has it too. A refresh never
  has it: a timer starts it, also within the activation of a click (spec;
  `page_refresh.rs`). A request without an activation cannot be measured with the probe
  tool, whose own `evaluate` activates the page: the unit tests of `fetch_metadata.rs` and
  `page_refresh.rs` cover it.
- `Upgrade-Insecure-Requests: 1` on navigations (also to URLs that are not
  trustworthy).

A script cannot set the `Sec-Fetch-*` names (`is_forbidden`). The mode of a
font request is `cors` with credentials for the same origin (CSS Fonts 4), as
Chromium sends; swb checks the CORS headers of a cross-origin font from an
`http:` or `https:` URL. Departures (listed in `referrer_probe.rs` and in the backlog): `crossorigin` on `img`,
`link` and classic `script` elements does not make the request a CORS request in swb, so
their `Sec-Fetch-Mode` is `no-cors`; `object` and `embed` load nothing; the track of a
`video` with `preload=none` is not requested; the static imports of a module script and
of a module worker carry the document's or the worker's URL as referrer, where Chromium
has the importing module's; `<meta name=referrer>` in the middle of a parsed document
counts for the whole parse step.

### 5. The refresh at the top level

HTML "shared declarative refresh steps". A top-level document follows its
`<meta http-equiv=refresh>` and the response header `Refresh`, as the documents of
frames did:

- The timer starts when the document has loaded (`load` fired, or no `load` will
  come). Each element that parses and the header start a timer; the shortest delay
  fires first (at equal delays the later element in tree order, and an element
  before the header; cases `refresh-meta-two-*`, `refresh-meta-first-*`). The URL of the header is relative to the response, the
  URL of the element to the document's base. A delay of at most 1 s (the integer
  part: `1.9` is 1) replaces the history entry, a longer one adds an entry
  (measured: Chromium; HTML says "replace" for all).
- A script that inserts a refresh `meta` element or changes its `content` arms a
  timer of its own; the earlier of two timers wins, and a content that changes to a
  longer delay leaves the first timer (`refresh-meta-changed-later`,
  `-inserted-longer`); removing the element does not stop a timer that runs
  (`refresh-meta-inserted`, `-changed`, `-removed`).
- A refresh to a fragment of the document scrolls, as a link does, and the
  document stays. Another navigation ends the refresh.
- The `Referer` of the refreshed request is the refreshing document's URL, and its
  `Sec-Fetch-Site` is relative to that document.
- A header or `content` value that does not parse (a negative or non-numeric delay, `1e0`,
  `+0`) gives no refresh; a `javascript:` URL is not followed, and a `data:` URL is refused
  at the top level (Chromium blocks the navigation of the top-level document to it).
- Limit: at most 64 refreshes in 10 s of page time (`MAX_NAVIGATIONS`, as the
  navigations of one frame), counted on the top-level frame. A page that refreshes
  itself without a delay, or two pages that refresh each other, loads 64 times and
  then stays; one warning says so. The limit ends the loop on the virtual clock too,
  where the page time stands still. A page with a pending refresh does not hold
  `wait_until_loaded`: only `--settle-ms`, the event loop or a window follows it.
  The hostile cases `refresh-*` (`hostile_cases/referrer.py`) show the bounds.

### 6. The certificate store

`swb_net`'s HTTP client builds its `ureq` agents (and so reads the certificates of
the system, 0.1 s to 0.2 s on some systems) at the first request, not when the
fetcher is made (`LazyAgents`): a headless run of a `file:` or `data:` page and the
tests that use no HTTPS never read them.

## Consequences

- Requests carry `Referer`, `Sec-Fetch-*` and `Upgrade-Insecure-Requests` on all
  platforms. The fork gated them with `cfg!(target_os = "macos")` constants; those
  are gone.
- The test double `Request::computed_headers` returns what the network fetcher
  would add, so that a simulated server can log the same headers. The wire is tested
  in `swb-net` (`the_referrer_is_sent_for_each_hop` and the tests of
  `fetch_metadata.rs`).
- `window.open()` and new windows do not exist in swb yet: the policy of
  `noreferrer` there belongs to the step that adds them.

## Sources

HTML Standard "shared declarative refresh steps" and the `meta` element
(<https://html.spec.whatwg.org/multipage/semantics.html#attr-meta-http-equiv-refresh>);
Referrer Policy (<https://w3c.github.io/webappsec-referrer-policy/>); Fetch
(<https://fetch.spec.whatwg.org/>); Fetch Metadata
(<https://w3c.github.io/webappsec-fetch-metadata/>); measurements in Chromium 148
(the cases named above). The fork files used are in the commit message of the step.
