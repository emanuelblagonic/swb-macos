# ADR 0172: The HTTP cache and `link rel=preload`

- Status: accepted (2026-12-23)
- Applies to: `crates/net/src/cache/`, `crates/net/src/network/cached.rs`,
  `crates/net/src/loader/share.rs`, `crates/engine/src/document/preload.rs`,
  `crates/swb/src/gui/remember.rs`

## Context

swb had no HTTP cache: each click loaded all files of a site again. Preload links did
nothing, so pages that load their sheets with
`<link rel=preload as=style onload="this.rel='stylesheet'">` (samsung.com) had no styles.

The behaviour comes from RFC 9111, the Fetch and HTML standards, and measurements of
Chrome 159 with pages from a local server (`tests/preload_links.rs`, `tests/http_cache.rs`,
`network/cached/tests.rs` have the values).

## Decision

1. **Preload links** (all systems). A `link rel=preload` starts a request for its `as`
   (`style`, `script`, `font`, `image` with `imagesrcset`, `fetch`, `track`) and fires `load`
   or `error`. A `type` or `media` that does not match, and an unknown `as`, do nothing. The
   next request with the same URL, destination, mode and credentials takes the response once,
   also in flight, and also if no cache may store it. No preload delays the window's `load`.
   A page has at most 4096 preloads and 64 MiB of bodies that nobody took. A `fetch()` with
   the redirect mode `error` or `manual` uses a redirected preload up and gets a `TypeError` or
   an opaque redirect (Chrome). A preload after the request of its element, still in flight,
   shares it if it is the same kind of request (Chrome: only images; a font loads twice in both).
   *The rule for all sharing:* the URL, the destination, the mode, the credentials and the origin
   are those of the request that was really sent. The document chooses, and the loader refuses
   what does not agree (`SharedDownload::join`). So `<script crossorigin>` is a CORS request now,
   as in the standard: without its header the script fails, and no script of another origin
   becomes a module that others can read.
2. **One download for several requests** (`SharedDownload`). The first request loads; the
   others wait in the loader and get a copy. Elements that want one script or sheet at the
   same time share it, as in Chrome, but only with a cache: other systems and headless runs
   keep their numbers of requests. Two `fetch()` calls do not share (Chrome). So the
   cache itself has no table of requests in flight.
3. **The cache is in the fetcher**, below redirects, CORS, tainting, the filters and the
   mixed content checks. These see a stored response as a new one and check it again.
   Cookies come from the network answer only; a stored `Set-Cookie` is not given out.
   - *Key*: the site of the top-level document, the site of the frame if it is another one,
     the URL without its fragment, and whether the request has credentials. A response that
     neither a cookie nor `Authorization` took part in answers both credentials modes (Chrome). Opaque origins and
     media elements stay outside. A request with `Range`, or with a condition or
     `Cache-Control: no-cache` of the script, goes to the server.
   - *Documents that another site asks for* (a link, a form or a frame of another site, a
     cross-site frame that navigates itself) have their own keys. Their requests carry no
     `SameSite=Strict` cookies, so they must not get, or give, a response of the site's own
     navigations. Chrome keeps cross-site navigations of the main frame apart too.
   - *Freshness*: RFC 9111 for a private cache, with `immutable`, `Pragma` and the heuristic
     of 10 % of the age since `Last-Modified`. One response per URL: a request that `Vary`
     does not fit replaces it (Chrome). A 304 updates the stored headers. An unsafe
     method that succeeds removes the response.
   - *Not stored*: `no-store`, status 206, a body that ended early, was damaged or was not
     read to its end, a file to save, and a body over 16 MiB.
   - *Memory*: 128 MiB, the least recently used goes first.
4. **The disk** (`cache/disk.rs`): `<profile>/cache/`, one file per response, written under
   another name and renamed when it is complete, with a SHA-256 over all of it. A file that
   does not fit is a miss and goes. One thread writes and removes; the loader's threads read;
   the page's thread does neither, and no lock is held
   during work with a file. A clear closes the folder for lookups at once, and the thread opens
   it when no old file is left. The clear itself makes one empty file, the mark that lets the next
   start finish it if this browser ends first. A request that began before a clear stores nothing
   after it: neither its response nor an old one that a 304 confirms. At most 512 MiB, a twentieth of the free space, and 50,000
   files. The profile's lock keeps a second swb away: it has the cache in memory only. Only
   the user can read the files.
5. **Modes.** The six cache modes of `fetch()`. `location.reload()` and Command+R validate
   the document, and the subresources follow the normal rules. Shift+Command+R loads
   everything until `load` around the cache. Back and forward take everything from the cache
   until `load`, also what is stale. Without scripts the end of the loads counts as `load`; a
   navigation of the user in a loaded frame (not one of a script) ends these special
   rules too.
6. **Switch.** `NetworkFetcher::with_cache` gives a fetcher a cache; without it there is none.
   Only the window on macOS has one. Linux, headless runs, replays and recordings do not:
   measurements and tests count requests. `rel=prefetch` works only with a cache.
   "Clear History and Site Data" empties the cache.

## Alternatives

- **A cache above the redirects and checks**, with filtered responses: a second place that
  has to repeat each check, and mistakes there leak data between origins.
- **SQLite or one big file with an index**: faster to open with many entries, but a damaged
  index loses everything, and it is a new dependency or much code. The start reads only names,
  sizes and times.
- **Several responses per URL for `Vary`**: allowed by the RFC; Chrome keeps one.

## Consequences

- A second load of samsung.com/hr asks the server for 5 of 90 files (before: all of them).
- A page with many small files makes many small files on the disk.
- Not done: `stale-while-revalidate`, `Range` requests from stored responses, `Link:` headers
  with preloads, prefetch in frame documents (roadmap, "HTTP cache and preload, the rest").
