//! `crypto.subtle` and `CryptoKey` (M22 step 4, ADR 0059): the cases of the Chromium probe
//! `tools/probes/web-crypto-subtle.json` with Chromium 148's values in
//! `crypto_subtle/cases.rs` (three equal runs of `swbtools probe --json`, then
//! `swbtools web-cases` and `just fmt`): the shape of the interfaces, `digest`, `importKey`,
//! HMAC, AES-CTR, AES-CBC and AES-GCM with their errors and messages, the order of the
//! checks, the copies of the buffers, and that each promise is settled when its call returns.
//! Each case runs with and without the GC stress mode.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

#[path = "crypto_subtle/cases.rs"]
mod cases;
mod common;

use common::{Departure, probe_failures_in};
use swb_web::ClockMode;

/// The values where swb departs from Chromium on purpose.
const SWB_VALUES: &[Departure] = &[
    (
        "departures",
        0,
        r#""DOMException NotSupportedError: Failed to execute 'generateKey' on 'SubtleCrypto': generateKey() is not supported by swb.""#,
        "swb has no `generateKey` (ADR 0059)",
    ),
    (
        "departures",
        1,
        r#""DOMException NotSupportedError: Failed to execute 'generateKey' on 'SubtleCrypto': generateKey() is not supported by swb.""#,
        "swb has no `generateKey` (ADR 0059)",
    ),
    (
        "departures",
        2,
        r#""DOMException NotSupportedError: Failed to execute 'generateKey' on 'SubtleCrypto': generateKey() is not supported by swb.""#,
        "swb has no `generateKey` (ADR 0059)",
    ),
    (
        "departures",
        3,
        r#""DOMException NotSupportedError: Failed to execute 'exportKey' on 'SubtleCrypto': exportKey() is not supported by swb.""#,
        "swb has no `exportKey` (ADR 0059)",
    ),
    (
        "departures",
        5,
        r#""DOMException NotSupportedError: The format jwk is not supported by swb.""#,
        "swb has no JWK keys (ADR 0059)",
    ),
    (
        "departures",
        9,
        r#""DOMException NotSupportedError: Failed to execute 'importKey' on 'SubtleCrypto': importKey of PBKDF2 keys is not supported by swb.""#,
        "swb makes keys only for HMAC and AES-CTR, AES-CBC and AES-GCM (ADR 0059)",
    ),
    (
        "departures",
        10,
        r#""DOMException NotSupportedError: Failed to execute 'importKey' on 'SubtleCrypto': importKey of HKDF keys is not supported by swb.""#,
        "swb makes keys only for HMAC and AES-CTR, AES-CBC and AES-GCM (ADR 0059)",
    ),
    (
        "departures",
        11,
        r#""DOMException NotSupportedError: Failed to execute 'importKey' on 'SubtleCrypto': importKey of AES-KW keys is not supported by swb.""#,
        "swb makes keys only for HMAC and AES-CTR, AES-CBC and AES-GCM (ADR 0059)",
    ),
    (
        "departures",
        12,
        r#""DOMException NotSupportedError: Failed to execute 'importKey' on 'SubtleCrypto': importKey of Ed25519 keys is not supported by swb.""#,
        "swb makes keys only for HMAC and AES-CTR, AES-CBC and AES-GCM (ADR 0059)",
    ),
    (
        "departures",
        13,
        r#""DOMException InvalidAccessError: key.algorithm does not match that of operation""#,
        "swb parses no parameters of the algorithms that it lacks: the key does not match (ADR 0059)",
    ),
    (
        "departures",
        18,
        r#""DOMException DataCloneError: Failed to execute 'postMessage' on 'MessagePort': CryptoKey object could not be cloned.""#,
        "swb does not clone a `CryptoKey` (ADR 0059)",
    ),
    (
        "departures",
        19,
        r#""DOMException DataCloneError: Failed to execute 'structuredClone' on 'Window': CryptoKey object could not be cloned.""#,
        "swb does not clone a `CryptoKey` (ADR 0059)",
    ),
    (
        "departures",
        20,
        r#""DOMException DataCloneError: Failed to execute 'structuredClone' on 'Window': CryptoKey object could not be cloned.""#,
        "swb does not clone a `CryptoKey` (ADR 0059)",
    ),
];

#[test]
fn probe_cases() {
    let failures = probe_failures_in(cases::CASES, SWB_VALUES, ClockMode::Virtual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
