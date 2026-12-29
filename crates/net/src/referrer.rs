//! The `Referer` header (Referrer Policy, <https://w3c.github.io/webappsec-referrer-policy/>).
//!
//! A request has a source and a policy, as in Fetch ([`ReferrerSource`],
//! `Request::referrer_policy`). The value depends on the URL of the hop, so the network
//! code computes it for each one, and a redirect response can change the policy.

use std::sync::{Mutex, PoisonError};

use url::Url;

use crate::headers::Headers;
use crate::site::is_downgrade;

/// Where the fetch of a request notes the `Referer` of its last hop, for the `referrer` of
/// the document that a navigation commits: a redirect can change the policy, so the
/// document cannot compute the header from its own policy alone. `Request::sent_referrer`
/// holds it.
#[derive(Default)]
pub struct SentReferrer {
    value: Mutex<Sent>,
}

/// What [`SentReferrer`] knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Sent {
    /// No hop of the request went out yet.
    #[default]
    NoHop,
    /// The last hop had no `Referer`.
    NoHeader,
    /// The last hop sent this `Referer`.
    Header(String),
}

impl SentReferrer {
    /// Notes the header of the hop that goes out now (`None`: it has none).
    pub(crate) fn note(&self, header: Option<String>) {
        *self.value.lock().unwrap_or_else(PoisonError::into_inner) =
            header.map_or(Sent::NoHeader, Sent::Header);
    }

    /// The header of the last hop that went out.
    pub fn get(&self) -> Sent {
        self.value
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PartialEq for SentReferrer {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for SentReferrer {}

impl std::fmt::Debug for SentReferrer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentReferrer")
            .field("value", &self.get())
            .finish()
    }
}

/// A longer referrer is cut to its origin ("determine request's Referrer", step 5).
const MAX_LENGTH: usize = 4096;

/// How much of its URL a document tells the server of a request.
///
/// <https://w3c.github.io/webappsec-referrer-policy/#referrer-policies>
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ReferrerPolicy {
    /// Nothing.
    NoReferrer,
    /// The URL, but nothing from a secure document to an insecure URL.
    NoReferrerWhenDowngrade,
    /// The URL to its own origin, nothing to others.
    SameOrigin,
    /// The origin.
    Origin,
    /// The origin, but nothing from a secure document to an insecure URL.
    StrictOrigin,
    /// The URL to its own origin, the origin to others.
    OriginWhenCrossOrigin,
    /// [`ReferrerPolicy::OriginWhenCrossOrigin`], but nothing from a secure document to
    /// an insecure URL.
    #[default]
    StrictOriginWhenCrossOrigin,
    /// The URL, always.
    UnsafeUrl,
}

impl ReferrerPolicy {
    /// The policy with this name (ASCII case-insensitive); `None` for an unknown or empty
    /// name.
    pub fn parse(name: &str) -> Option<ReferrerPolicy> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "no-referrer" => ReferrerPolicy::NoReferrer,
            "no-referrer-when-downgrade" => ReferrerPolicy::NoReferrerWhenDowngrade,
            "same-origin" => ReferrerPolicy::SameOrigin,
            "origin" => ReferrerPolicy::Origin,
            "strict-origin" => ReferrerPolicy::StrictOrigin,
            "origin-when-cross-origin" => ReferrerPolicy::OriginWhenCrossOrigin,
            "strict-origin-when-cross-origin" => ReferrerPolicy::StrictOriginWhenCrossOrigin,
            "unsafe-url" => ReferrerPolicy::UnsafeUrl,
            _ => return None,
        })
    }

    /// The policy of a `<meta name="referrer">`, which also has four old names.
    ///
    /// <https://html.spec.whatwg.org/multipage/semantics.html#meta-referrer>
    pub fn parse_meta(content: &str) -> Option<ReferrerPolicy> {
        match content.trim().to_ascii_lowercase().as_str() {
            "never" => Some(ReferrerPolicy::NoReferrer),
            "default" => Some(ReferrerPolicy::default()),
            "always" => Some(ReferrerPolicy::UnsafeUrl),
            "origin-when-crossorigin" => Some(ReferrerPolicy::OriginWhenCrossOrigin),
            other => ReferrerPolicy::parse(other),
        }
    }

    /// The policy of the `Referrer-Policy` headers of a response: the last known name of
    /// the list.
    pub fn of_response(headers: &Headers) -> Option<ReferrerPolicy> {
        headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("referrer-policy"))
            .flat_map(|(_, value)| value.split(','))
            .filter_map(ReferrerPolicy::parse)
            .last()
    }
}

/// Where the referrer of a request comes from (Fetch's "referrer").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ReferrerSource {
    /// The document or worker that makes the request: its owner fills in the URL. A
    /// request that stays so sends nothing.
    #[default]
    Client,
    /// None.
    Nothing,
    /// This URL.
    Url(Url),
}

/// The origin of `source` and `/`, as a referrer that holds only the origin; `None` for an
/// opaque origin (Referrer Policy "strip url for use as a referrer", origin-only flag).
///
/// <https://w3c.github.io/webappsec-referrer-policy/#strip-url>
pub fn referrer_origin(source: &Url) -> Option<String> {
    let origin = source.origin();
    origin
        .is_tuple()
        .then(|| format!("{}/", origin.ascii_serialization()))
}

/// `url` without its credentials (Referrer Policy "strip url for use as a referrer"). The
/// fragment stays: [`referrer_for`] removes it itself.
pub fn without_credentials(url: &Url) -> Url {
    let mut url = url.clone();
    // A URL that cannot have credentials has none to remove.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url
}

/// The referrer that a request of a document at `source` sends to `target`: `None` under
/// a policy that says so, and for a source that is no `http:` or `https:` URL.
///
/// <https://w3c.github.io/webappsec-referrer-policy/#determine-requests-referrer>
pub fn referrer_for(source: &Url, policy: ReferrerPolicy, target: &Url) -> Option<String> {
    if !matches!(source.scheme(), "http" | "https") {
        return None;
    }
    // `http:` and `https:` URLs have a tuple origin.
    let origin = || referrer_origin(source).unwrap_or_default();
    let full = || {
        let mut url = without_credentials(source);
        url.set_fragment(None);
        let url = String::from(url);
        if url.len() > MAX_LENGTH {
            origin()
        } else {
            url
        }
    };
    let same_origin = source.origin() == target.origin();
    let refused = match policy {
        ReferrerPolicy::NoReferrer => true,
        ReferrerPolicy::SameOrigin => !same_origin,
        ReferrerPolicy::StrictOrigin
        | ReferrerPolicy::StrictOriginWhenCrossOrigin
        | ReferrerPolicy::NoReferrerWhenDowngrade => is_downgrade(source, target),
        ReferrerPolicy::Origin
        | ReferrerPolicy::OriginWhenCrossOrigin
        | ReferrerPolicy::UnsafeUrl => false,
    };
    let only_origin = match policy {
        ReferrerPolicy::Origin | ReferrerPolicy::StrictOrigin => true,
        ReferrerPolicy::OriginWhenCrossOrigin | ReferrerPolicy::StrictOriginWhenCrossOrigin => {
            !same_origin
        }
        _ => false,
    };
    (!refused).then(|| if only_origin { origin() } else { full() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn the_policies() {
        let source = url("https://me:pw@a.test/p?q#f");
        let full = Some("https://a.test/p?q");
        let origin = Some("https://a.test/");
        // To the same origin, to another one, and to an insecure one.
        for (name, own, other, insecure) in [
            ("no-referrer", None, None, None),
            ("no-referrer-when-downgrade", full, full, None),
            ("same-origin", full, None, None),
            ("origin", origin, origin, origin),
            ("strict-origin", origin, origin, None),
            ("origin-when-cross-origin", full, origin, origin),
            ("Strict-Origin-When-Cross-Origin", full, origin, None),
            ("unsafe-url", full, full, full),
        ] {
            let policy = ReferrerPolicy::parse(name).unwrap();
            for (target, expected) in [
                ("https://a.test/x", own),
                ("https://b.test/", other),
                ("http://b.test/", insecure),
            ] {
                let value = referrer_for(&source, policy, &url(target));
                assert_eq!(value.as_deref(), expected, "{name} {target}");
            }
        }
    }

    #[test]
    fn sources_without_a_referrer_and_long_ones() {
        let target = url("https://a.test/");
        for source in [
            "about:blank",
            "file:///a",
            "data:,a",
            "blob:https://a.test/1",
        ] {
            let value = referrer_for(&url(source), ReferrerPolicy::UnsafeUrl, &target);
            assert_eq!(value, None, "{source}");
        }
        let long = url(&format!("https://a.test/{}", "x".repeat(5000)));
        let value = referrer_for(&long, ReferrerPolicy::default(), &target);
        assert_eq!(value.as_deref(), Some("https://a.test/"));
    }

    #[test]
    fn the_last_known_name_counts() {
        let headers = |values: &[&str]| -> Headers {
            values
                .iter()
                .map(|value| ("Referrer-Policy", (*value).to_owned()))
                .collect()
        };
        let policy = |values: &[&str]| ReferrerPolicy::of_response(&headers(values));
        assert_eq!(
            policy(&["no-referrer, origin, future"]),
            Some(ReferrerPolicy::Origin)
        );
        assert_eq!(
            policy(&["origin", "same-origin"]),
            Some(ReferrerPolicy::SameOrigin)
        );
        assert_eq!(policy(&["", "default"]), None);
        assert_eq!(
            ReferrerPolicy::parse_meta("Never"),
            Some(ReferrerPolicy::NoReferrer)
        );
    }
}
