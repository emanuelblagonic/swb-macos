//! Subresource Integrity (<https://www.w3.org/TR/SRI/>): the hashes that a
//! page wants of a resource, and the check of a body against them.
//!
//! - **Parse.** The metadata is a list of `algorithm-digest?options` between
//!   ASCII whitespace. `sha256`, `sha384` and `sha512` count, in lower case; other
//!   algorithms, and digests with characters that base64 and base64url do not
//!   have, say nothing. Only the digests of the strongest algorithm are kept:
//!   one of them must match. A digest with the right characters that no body can
//!   have (a wrong length) stays, so nothing matches it.
//! - **`ed25519`** (signatures, in the editor's draft and in Chromium) asks for a
//!   signature in the headers, which swb cannot verify: such a resource is
//!   blocked, as Chromium blocks one without a valid signature.
//! - **Check.** The body after its content coding, whatever the status. An
//!   opaque response always fails: its hash would tell the page what is in it.
//!
//! The loader does the check for each request on its own, after the
//! [`SharedDownload`](crate::SharedDownload), so a request that takes the response
//! of another one is checked too ([`Request::integrity`](crate::Request::integrity)).
//! All rules are measured in Chromium 159 (ADR 0076).

use std::sync::Arc;

use sha2::{Digest, Sha256, Sha384, Sha512};
use url::Url;

use crate::cors::ResponseKind;
use crate::data_url::base64_value;
use crate::error::NetError;

/// A hash function, from the weakest to the strongest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Algorithm {
    Sha256,
    Sha384,
    Sha512,
}

/// The names of the algorithms; `None` is a signature. Chromium also takes the
/// names with a hyphen.
const NAMES: [(&str, Option<Algorithm>); 7] = [
    ("sha256", Some(Algorithm::Sha256)),
    ("sha384", Some(Algorithm::Sha384)),
    ("sha512", Some(Algorithm::Sha512)),
    ("sha-256", Some(Algorithm::Sha256)),
    ("sha-384", Some(Algorithm::Sha384)),
    ("sha-512", Some(Algorithm::Sha512)),
    ("ed25519", None),
];

impl Algorithm {
    fn name(self) -> &'static str {
        match self {
            Algorithm::Sha256 => "SHA-256",
            Algorithm::Sha384 => "SHA-384",
            Algorithm::Sha512 => "SHA-512",
        }
    }

    fn hash(self, body: &[u8]) -> Vec<u8> {
        match self {
            Algorithm::Sha256 => Sha256::digest(body).to_vec(),
            Algorithm::Sha384 => Sha384::digest(body).to_vec(),
            Algorithm::Sha512 => Sha512::digest(body).to_vec(),
        }
    }
}

/// What a page wants of the bytes of a resource (SRI "integrity metadata").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Integrity {
    /// The strongest algorithm and its digests, sorted. An empty digest stands for
    /// one that is no base64: no hash is empty.
    hashes: Option<(Algorithm, Vec<Vec<u8>>)>,
    /// A signature is wanted.
    signed: bool,
}

impl Integrity {
    /// SRI "parse metadata".
    fn parse(metadata: &str) -> Integrity {
        let mut integrity = Integrity::default();
        // One message for all bad tokens: a page can send a million of them.
        let mut bad = None;
        for token in metadata.split_ascii_whitespace() {
            let hash = token.split('?').next().unwrap_or_default();
            let known = NAMES.iter().find_map(|&(name, algorithm)| {
                let digest = hash.strip_prefix(name)?.strip_prefix('-')?;
                Some((algorithm, digest))
            });
            let Some((algorithm, digest)) = known else {
                bad = bad.or(Some((hash, "no known algorithm")));
                continue;
            };
            if digest.is_empty() || !digest.bytes().all(is_digest_byte) {
                bad = bad.or(Some((hash, "no base64 digest")));
                continue;
            }
            let Some(algorithm) = algorithm else {
                integrity.signed = true;
                continue;
            };
            let digest = decode(digest).unwrap_or_default();
            match &mut integrity.hashes {
                Some((strongest, digests)) if *strongest == algorithm => digests.push(digest),
                Some((strongest, _)) if *strongest > algorithm => {}
                hashes => *hashes = Some((algorithm, vec![digest])),
            }
        }
        if let Some((hash, fault)) = bad {
            let start: String = hash.chars().take(100).collect();
            log::warn!("integrity: {start:?} has {fault}; it does not count");
        }
        if let Some((_, digests)) = &mut integrity.hashes {
            digests.sort_unstable();
            digests.dedup();
        }
        integrity
    }

    /// The `integrity` of an element or of an import map; `None` if it asks for
    /// nothing.
    pub fn of_element(metadata: &str) -> Option<Arc<Integrity>> {
        let integrity = Integrity::parse(metadata);
        (integrity != Integrity::default()).then(|| Arc::new(integrity))
    }

    /// The `integrity` of a `fetch()`: any text that is not empty refuses an opaque
    /// response, also if it asks for nothing else (measured).
    pub fn of_fetch(metadata: &str) -> Option<Arc<Integrity>> {
        (!metadata.is_empty()).then(|| Arc::new(Integrity::parse(metadata)))
    }

    /// SRI "do bytes match metadataList?" for the body of a response of `kind` to
    /// the request of `url`.
    ///
    /// # Errors
    ///
    /// [`NetError::Integrity`] if the response may not be used.
    pub fn check(&self, url: &Url, kind: ResponseKind, body: &[u8]) -> Result<(), NetError> {
        let refuse = |why: String| Err(NetError::Integrity(why));
        if matches!(kind, ResponseKind::Opaque | ResponseKind::OpaqueRedirect) {
            return refuse(format!(
                "Subresource Integrity: The resource '{url}' has an integrity attribute, but the \
                 resource requires the request to be CORS enabled to check the integrity, and it \
                 is not. The resource has been blocked because the integrity cannot be enforced."
            ));
        }
        if self.signed {
            return refuse(format!(
                "Subresource Integrity: The resource '{url}' must have a signature, which swb \
                 cannot verify. The resource has been blocked."
            ));
        }
        let Some((algorithm, digests)) = &self.hashes else {
            return Ok(());
        };
        let hash = algorithm.hash(body);
        if digests.contains(&hash) {
            return Ok(());
        }
        let name = algorithm.name();
        refuse(format!(
            "Failed to find a valid digest in the 'integrity' attribute for resource '{url}' with \
             computed {name} integrity '{}'. The resource has been blocked.",
            encode(&hash)
        ))
    }
}

/// A character of base64 or base64url, with the padding.
fn is_digest_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'-' | b'_' | b'=')
}

/// The bytes of `digest` in base64 or base64url, with or without padding.
fn decode(digest: &str) -> Option<Vec<u8>> {
    let digest = digest.trim_end_matches('=').as_bytes();
    if digest.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(digest.len() / 4 * 3 + 2);
    for group in digest.chunks(4) {
        let mut bits: u32 = 0;
        for &byte in group {
            let byte = match byte {
                b'-' => b'+',
                b'_' => b'/',
                byte => byte,
            };
            bits = (bits << 6) | u32::from(base64_value(byte)?);
        }
        bits <<= 6 * (4 - group.len());
        let [_, first, second, third] = bits.to_be_bytes();
        bytes.extend([first, second, third].into_iter().take(group.len() - 1));
    }
    Some(bytes)
}

/// `bytes` in base64, for the message.
pub(crate) fn encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let at = |i: usize| u32::from(group.get(i).copied().unwrap_or(0));
        let bits = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..4 {
            text.push(if i <= group.len() {
                char::from(ALPHABET[(bits >> (18 - 6 * i)) as usize & 63])
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &[u8] = b"abc";

    /// `sha256-` and so on of [`BODY`].
    fn good(algorithm: Algorithm) -> String {
        let name = algorithm.name().replace("SHA-", "sha");
        format!("{name}-{}", encode(&algorithm.hash(BODY)))
    }

    /// The hash of another body.
    fn bad(algorithm: Algorithm) -> String {
        let name = algorithm.name().replace("SHA-", "sha");
        format!("{name}-{}", encode(&algorithm.hash(b"other")))
    }

    fn passes_as(metadata: &str, kind: ResponseKind) -> bool {
        let url = Url::parse("https://a.test/x.js").unwrap();
        Integrity::of_element(metadata)
            .is_none_or(|integrity| integrity.check(&url, kind, BODY).is_ok())
    }

    fn passes(metadata: &str) -> bool {
        passes_as(metadata, ResponseKind::Basic)
    }

    use Algorithm::{Sha256, Sha384, Sha512};

    #[test]
    fn a_known_hash() {
        // The digest of "abc" in FIPS 180-2.
        assert_eq!(
            good(Sha256),
            "sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
        for algorithm in [Sha256, Sha384, Sha512] {
            assert!(passes(&good(algorithm)));
            assert!(!passes(&bad(algorithm)));
        }
    }

    /// The names of the cases of the measurement in Chromium 159.
    #[test]
    fn the_metadata_as_in_chromium() {
        let (g, b) = (good(Sha256), bad(Sha256));
        let bare = g.trim_end_matches('=').to_owned();
        let cases = [
            ("", true),
            ("  ", true),
            ("md5-abcd", true),
            ("sha1-ngRVsQpWIb6O3stxsN+ZRZsgHIg=", true),
            // The names are in lower case.
            (&b.replace("sha", "SHA"), true),
            (&good(Sha512).replace('+', "-").replace('/', "_"), true),
            (&bare, true),
            (&format!("{bare}==="), true),
            (b.trim_end_matches('='), false),
            // The strongest algorithm decides alone.
            (&format!("{g} {}", bad(Sha512)), false),
            (&format!("{} {b}", good(Sha512)), true),
            (&format!("{b} {}", good(Sha384)), true),
            (&format!("{} {}", bad(Sha512), good(Sha512)), true),
            (&format!("{g}?foo=bar"), true),
            (&format!("{b}?foo"), false),
            ("sha256-!!!!", true),
            ("sha256-", true),
            ("sha256", true),
            ("sha256-?a", true),
            // A digest that no body has.
            ("sha256-YWJj", false),
            ("sha256-A", false),
            ("sha256-=", false),
            ("sha256--_+/", false),
            (&format!("{bare}A"), false),
            (&bare[..bare.len() - 1], false),
            (&format!("sha512-!!! {b}"), false),
            (&format!("sha512-!!! {g}"), true),
            (&format!("sha512-YWJj {g}"), false),
            (&format!("{b}\t\n\u{c} {g}"), true),
            (&format!("{b},{g}"), true),
            (&format!("\"{g}\""), true),
            (&b.replace("sha", "sha-"), false),
            (&g.replace("sha", "sha-"), true),
            ("sha-1-YWJj", true),
            (
                "ed25519-JrQLj5P/89iXES9+vFgrIy29clF9CC/oPPsw3c5D0bs=",
                false,
            ),
            (&format!("ed25519-JrQL {g}"), false),
            ("ed25519-!!", true),
            ("sha256-\u{e9}\u{20ac}", true),
        ];
        for (metadata, expected) in cases {
            assert_eq!(passes(metadata), expected, "{metadata:?}");
        }
    }

    #[test]
    fn an_opaque_response_never_passes() {
        for kind in [ResponseKind::Opaque, ResponseKind::OpaqueRedirect] {
            assert!(!passes_as(&good(Sha256), kind));
            // An element that asks for nothing loads; a `fetch()` does not.
            assert!(passes_as("md5-abcd", kind));
            let url = Url::parse("https://a.test/").unwrap();
            for metadata in ["md5-abcd", " "] {
                let fetch = Integrity::of_fetch(metadata).unwrap();
                assert!(fetch.check(&url, kind, BODY).is_err());
                assert!(fetch.check(&url, ResponseKind::Cors, BODY).is_ok());
            }
        }
        assert!(Integrity::of_fetch("").is_none());
    }

    #[test]
    fn equal_wishes_are_equal() {
        let (g, b) = (good(Sha256), bad(Sha256));
        let of = |text: &str| Integrity::of_element(text);
        assert_eq!(of(&format!(" {g} ")), of(&g));
        assert_eq!(of(&format!("{g} {b}")), of(&format!("{b} md5-a {g} {g}")));
        assert_ne!(of(&g), of(&format!("{g} {b}")));
        assert_ne!(of(&g), of(&good(Sha512)));
    }
}
