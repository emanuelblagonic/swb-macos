# ADR 0059: Web Crypto and secure contexts

- Status: accepted (M22 step 4)
- Date: 2026-12-18
- Replaces the statement of ADR 0028 section 13 that swb has no
  `crypto.subtle`. Uses the realm traits of ADR 0057 section 3 (`secure`
  was reserved there for this step).

## Context

The challenge of git.kernel.org (Anubis 1.28.2) hashes with
`crypto.subtle.digest` when `self.isSecureContext` is true and the method
exists, and with SHA-256 in JavaScript otherwise. In swb the JavaScript
hash runs at 5 kH/s per worker: a challenge takes 105 s on average (M22
step 1). hls.js, YouTube and the AWS WAF script of Ars Technica use
`crypto.subtle` as soon as it exists: `importKey` with HMAC, AES-CTR,
AES-CBC and AES-GCM, `sign` and `encrypt`.

Chromium 148 was measured with the probe files
`tools/probes/web-crypto-subtle.json` and `web-secure-context.json`, and
with `swbtools replay` of small fixtures at an insecure, a secure and a
local origin.

## Decision

### 1. Scope

- `isSecureContext` on `Window` and `WorkerGlobalScope`.
- `SubtleCrypto` and `CryptoKey` (`[SecureContext]`, in pages and
  dedicated workers):
  - `digest` with SHA-1, SHA-256, SHA-384 and SHA-512;
  - `importKey` with the format `raw` (and `raw-secret`) for HMAC,
    AES-CTR, AES-CBC and AES-GCM;
  - HMAC `sign` and `verify`;
  - `encrypt` and `decrypt` of the three AES modes, with all their
    parameters.
- `generateKey`, `deriveKey`, `deriveBits`, `exportKey`, `wrapKey` and
  `unwrapKey` exist and reject with `NotSupportedError`, so that a page
  finds the same names as in Chromium.

### 2. Secure contexts

`RealmTraits.secure` is the flag of a realm. It is fixed when the realm is
made:

- A document is secure if its URL and the URLs of all its ancestors are
  potentially trustworthy. `swb_net::is_potentially_trustworthy` follows
  the Secure Contexts specification: `https:`, `wss:`, `file:`, `http:`
  and `ws:` to a loopback host, `about:blank` and `about:srcdoc`, and
  `blob:` by the origin of the URL inside it. `data:` is not trustworthy.
- The sandbox does not change the flag.
- A worker is secure if its owner is.

In a realm that is not secure, the `[SecureContext]` names are not
defined: `crypto.subtle`, `crypto.randomUUID`, `SubtleCrypto`,
`CryptoKey`, `Clipboard` and `navigator.clipboard`. Chromium 148 does the
same (14 kinds of document and worker at three origins). Before this step
`randomUUID` and the clipboard were visible on every origin.

### 3. The promise settles when the call returns

The work runs at the call, on the script's thread, and the promise is
resolved or rejected before the call returns. Its reactions are
microtasks of the same checkpoint: a `then` that the page adds after the
call runs after the microtasks that were queued before the call, and
before those that are queued after it. A digest of 64 MiB is also settled
when the call returns.

Chromium 148 does this (three equal runs; the probe case `order`). The
specification queues a task for the result, and the plan of this step
said so too; swb follows the measurement. A side effect: the time and the
order are deterministic without a queue of jobs.

### 4. Algorithms

The primitives come from RustCrypto (MIT or Apache-2.0): `sha1`, `sha2`,
`hmac`, `aes`, `cbc` and `ghash`.

AES-GCM and AES-CTR are built on `aes` (and `ghash`), not taken from the
crates `aes-gcm` and `ctr`:

- Chromium takes a GCM IV of any length from 1 byte, and the tag lengths
  32, 64 and 96 to 128 bits. The types of `aes-gcm` fix these at compile
  time.
- The counter of Web Crypto's AES-CTR wraps inside its low `length` bits
  (1 to 128). `ctr` has only 32, 64 and 128.

The two constructions follow NIST SP 800-38D and SP 800-38A. They are
tested against the vectors of those documents and against 176 answers of
Chromium. Keys of 192 bits give `OperationError`, as in Chromium.

### 5. Conversions and errors

swb makes Chromium's checks, with its messages and in its order:

1. The arguments: the `CryptoKey` in the generated glue, the buffers,
   and for `importKey` the key data, the format and the usages.
2. The algorithm: its name, then the members of the dictionary in
   Chromium's order. A member is present if `HasProperty` is true, also
   when its value is `undefined`.
3. The algorithm of the key (`InvalidAccessError`), the usages, then the
   values.

A `TypeError` or `NotSupportedError` from the normalization has the text
"Failed to execute 'digest' on 'SubtleCrypto': ...". The errors of the
operations (`DataError`, `OperationError`, `InvalidAccessError`,
`SyntaxError`) have no prefix. The buffers are copied at the call; a
detached buffer is empty. `CryptoKey.algorithm` and `usages` give a new
object at each read, as in Chromium.

### 6. Limits

- A call works through its data in slices of 4 MiB and calls
  `Runtime::check_time()` after each slice. So the time limit of the task
  (5 s) and `terminate()` of a worker end a call in the middle of a big
  buffer.
- The input is copied once. `encrypt` and `decrypt` work in place, and the
  vector becomes the `ArrayBuffer` without a second copy.
- The result must fit the heap of the runtime (512 MiB). Before the work,
  the call checks with `array_buffer_fits`; a result that cannot fit
  rejects with a `RangeError` before the input is copied.
- A buffer of a page is smaller than 512 MiB, so a digest of 1 GiB cannot
  occur. A digest of 400 MiB takes 295 ms.

### 7. Departures from Chromium

- (a) The six methods of section 1 and the formats other than `raw`
  reject with `NotSupportedError`. The algorithms that Chromium has and
  swb has not (ECDSA, RSA, Ed25519, PBKDF2, HKDF, ECDH, X25519, AES-KW)
  reject without a check of their parameters.
- (b) A `CryptoKey` cannot be cloned (`structuredClone`, `postMessage`):
  `DataCloneError`.
- (c) A result that does not fit the heap of the runtime fails; Chromium
  encrypts 400 MiB.
- (d) A window that a navigation reuses (the initial `about:blank`) keeps
  its secure flag. swb loads no frame from a `blob:` URL, and does not
  block mixed content (an `http:` frame in an `https:` page).
- (e) Chromium reads the member `hash` of `HmacImportParams` twice; swb
  reads it once. Only a getter that counts its calls can see this.

## Consequences

- The challenge of git.kernel.org takes 1.9 s on average (447 kH/s per
  worker, 10 challenges at difficulty 5); it took 105 s before.
- Pages that test for `crypto.subtle` find it on `https` and local
  origins. On an insecure origin they lose `crypto.randomUUID` and the
  clipboard, as in Chromium.
- Later work can add `generateKey` and `exportKey` for AES and HMAC (each
  is small), JWK, PBKDF2 and HKDF, and the cloning of keys. No target
  needs them now.
