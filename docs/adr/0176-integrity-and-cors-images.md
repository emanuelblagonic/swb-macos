# ADR 0176: Subresource Integrity and images with CORS

- Status: accepted (2026-12-23)
- Applies to: `crates/net/src/integrity.rs`, `crates/net/src/loader.rs`,
  `crates/web/src/scripts/`, `crates/web/src/fetch/`, `crates/engine/src/access.rs`,
  `crates/engine/src/resources.rs`, `crates/engine/src/document/`

## Context

A page says with `integrity` which bytes it accepts from a server that it does not trust.
swb stored the attribute and ran the file anyway. The attribute `crossorigin` of an image had
no effect, so a page could not read an image of another origin back from a canvas, also when
the server allows it (found on stripe.com).

Both are security rules. The behaviour comes from the Subresource Integrity, HTML and Fetch
standards and from measurements of Chrome 159 with pages on two origins of a local server. The
tests have the values (`loader/tests/integrity.rs`, `tests/integrity.rs`, `tests/cors_images.rs`).

## Decision

1. **The loader checks the hashes, for each request.** `Request::integrity` holds the
   metadata. The check is after redirects, CORS, tainting and the content coding, and before
   anyone gets a byte. A request that waits for the download of another one checks its own
   metadata. A body that would arrive in parts is loaded whole first. A `blob:` URL is not
   on the network: the runtime has the bytes and checks them there.
   - SHA-256, SHA-384 and SHA-512, in base64 or base64url. Only the hashes of the strongest
     algorithm count, one of them must fit. What cannot be read is ignored.
   - A response of another origin without CORS fails, because the event would tell the page
     something about the file. For `fetch()`, any text that is not empty is enough.
   - The status does not matter: the body of a 404 is checked too.
   - Chrome also knows Ed25519 signatures (`ed25519-...`). swb cannot verify them. It refuses
     such a file and does not run what the page wants signed.
2. **Where the metadata comes from.** The `integrity` attribute of `script`, of
   `link rel=stylesheet`, `modulepreload` and `preload` (as `script` or `style` only), and
   `fetch()`. It counts when the request is made; a later change does nothing. Modules
   without the attribute, also those that other modules import, have the `integrity` of the
   import map for their URL with its fragment. The first map that names a URL wins, so a script
   that runs later cannot take a rule back. A module that is in the module map is not checked
   again (HTML and Chrome).
3. **Integrity and preloads.** A request with other metadata than the preload loads the
   file again. A request without metadata takes the preload with its metadata, so it fails
   if the preload failed.
4. **An image is its URL and how it was asked for** (`ImageKey`: URL, mode, credentials).
   This is the key of every table of images: the decoded images, the elements that wait, the
   lazy loads, the animations and the flags for canvases. So the image that came without CORS and the
   one that came with it are never the same entry, and the compiler finds a lookup that
   forgets the mode. A document has one origin, which HTML also has in the key.
5. **A canvas is unclean if in doubt.** `Images::clean` lists the images that a page may
   read; nothing recorded means unclean. An image gets there if a CORS request of its
   own key passed the check on every hop, or without CORS if no redirect left the origin.
   The flag belongs to the pixels that are drawn, not to what `crossorigin` says now.
6. **A style sheet with `crossorigin` is a CORS request.** Sheets of a CDN with `integrity`
   need it. Scripts can read the rules of such a sheet (`cssRules`).

## Consequences

- A sheet or an image with `crossorigin` whose server sends no CORS header fails now, as in
  Chrome. Before, it was shown.
- `<video poster>` follows the `crossorigin` of its video, as Chrome does (the standard has no
  CORS there).
- Departures: signed files are refused; an image with a 404 status fails although its
  file is an image (as before); the refusal is in the log of swb, without the exact line that
  Chrome has in its console for elements; web fonts still load without CORS; CSS images of
  another origin have no CORS mode (`mask-image` needs one).
