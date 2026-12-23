//! The `Sec-Fetch-*` headers (Fetch Metadata, <https://w3c.github.io/webappsec-fetch-metadata/>)
//! and `Upgrade-Insecure-Requests`: they tell a server what a request is for and from
//! where it comes, so that it can refuse requests of other sites. Some servers
//! (facebook.com) refuse navigations without them.
//!
//! swb sends them on macOS only ([`SENDS_FETCH_METADATA`]): the port does not change what
//! swb does on Linux.

use url::{Origin, Url};

use crate::request::{Destination, Request, RequestMode};
use crate::site::{is_potentially_trustworthy, same_site_as_url};

/// True if requests carry the headers of this module.
pub const SENDS_FETCH_METADATA: bool = cfg!(target_os = "macos");

/// The names of the headers. Only the network code sets the first four: they are forbidden
/// request-header names ([`is_forbidden`]).
const NAMES: [&str; 5] = [
    "sec-fetch-site",
    "sec-fetch-mode",
    "sec-fetch-user",
    "sec-fetch-dest",
    "upgrade-insecure-requests",
];

/// True for the headers of this module that a request cannot replace.
pub(crate) fn is_forbidden(name: &str) -> bool {
    name.starts_with("sec-fetch-")
}

/// How far the URLs of a request are from the origin that made it; the farther one is
/// the greater one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SiteDistance {
    /// The same origin.
    #[default]
    SameOrigin,
    /// Another origin of the same site.
    SameSite,
    /// Another site.
    CrossSite,
}

impl SiteDistance {
    /// The distance of `url` from the origin `initiator`; `None` is far from all.
    pub(crate) fn between(initiator: Option<&Origin>, url: &Url) -> SiteDistance {
        match initiator {
            Some(origin) if origin.is_tuple() && *origin == url.origin() => {
                SiteDistance::SameOrigin
            }
            Some(origin) if same_site_as_url(origin, url) => SiteDistance::SameSite,
            _ => SiteDistance::CrossSite,
        }
    }
}

/// The headers for the current URL of `request`, with their names. A URL that
/// is not potentially trustworthy gets no `Sec-Fetch-*` headers.
pub(crate) fn headers(request: &Request) -> [(&'static str, Option<String>); 5] {
    let navigation = request.mode == RequestMode::Navigate;
    let secure = SENDS_FETCH_METADATA && is_potentially_trustworthy(&request.url);
    let value = |condition: bool, text: &str| condition.then(|| text.to_owned());
    let [site, mode, user, destination, upgrade] = NAMES;
    [
        (site, value(secure, site_of(request))),
        (mode, value(secure, request.mode.as_str())),
        (
            user,
            value(secure && navigation && request.user_activated, "?1"),
        ),
        (
            destination,
            value(secure, destination_name(request.destination)),
        ),
        (upgrade, value(SENDS_FETCH_METADATA && navigation, "1")),
    ]
}

/// The value of `Sec-Fetch-Site`: the farthest of the URLs of the request, or `none`
/// for a navigation that the user started.
fn site_of(request: &Request) -> &'static str {
    if request.initiator.is_none() && request.is_top_level_navigation() {
        return "none";
    }
    let here = SiteDistance::between(request.initiator.as_ref(), &request.url);
    match here.max(request.redirect_distance) {
        SiteDistance::SameOrigin => "same-origin",
        SiteDistance::SameSite => "same-site",
        SiteDistance::CrossSite => "cross-site",
    }
}

/// Fetch's name of a destination; the requests of scripts have the empty one.
fn destination_name(destination: Destination) -> &'static str {
    match destination {
        Destination::Other => "empty",
        known => known.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    /// The headers of a request to `target` from a document at `source`.
    fn sent(source: Option<&str>, target: &str, destination: Destination) -> Vec<String> {
        let initiator = source.map(|source| url(source).origin());
        let mut request = Request::get(url(target), destination).with_initiator(initiator);
        request.user_activated = true;
        values(&request)
    }

    fn values(request: &Request) -> Vec<String> {
        let values = headers(request).into_iter();
        values.map(|(_, v)| v.unwrap_or_default()).collect()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_headers_name_the_source_and_the_use() {
        let own = Some("https://a.test/p");
        assert_eq!(
            sent(None, "https://a.test/", Destination::Document),
            ["none", "navigate", "?1", "document", "1"]
        );
        assert_eq!(
            sent(own, "https://a.test/i.png", Destination::Image),
            ["same-origin", "no-cors", "", "image", ""]
        );
        assert_eq!(
            sent(own, "https://a.test:444/", Destination::IFrame),
            ["same-site", "navigate", "?1", "iframe", "1"]
        );
        assert_eq!(
            sent(own, "https://b.test/", Destination::Other),
            ["cross-site", "no-cors", "", "empty", ""]
        );
        // The scheme is a part of the site, and a subresource without an initiator is
        // from nowhere.
        for source in [Some("http://a.test/"), None] {
            assert_eq!(
                sent(source, "https://a.test/", Destination::Script)[0],
                "cross-site"
            );
        }
        // An insecure URL.
        assert_eq!(
            sent(own, "http://a.test/", Destination::Document),
            ["", "", "", "", "1"]
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_redirect_through_another_site_stays_cross_site() {
        let origin = url("https://example.com/").origin();
        let mut request = Request::get(url("https://example.com/1"), Destination::Image)
            .with_initiator(Some(origin));
        for (next, expected) in [
            ("https://w.example.com/", "same-site"),
            ("https://example.com/2", "same-site"),
            ("https://example.org/", "cross-site"),
            ("https://example.com/3", "cross-site"),
        ] {
            request.note_redirect();
            request.url = url(next);
            assert_eq!(values(&request)[0], expected, "{next}");
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn other_systems_send_none() {
        let sent = sent(None, "https://a.test/", Destination::Document);
        assert!(sent.iter().all(String::is_empty));
    }
}
