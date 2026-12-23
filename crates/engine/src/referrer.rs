//! `document.referrer` of frame documents (Referrer Policy,
//! <https://w3c.github.io/webappsec-referrer-policy/>, default policy
//! `strict-origin-when-cross-origin`; ADR 0031 section 3 and "Done (feature 14b)").
//!
//! The initial `about:blank` document of a frame is no navigation: it has the URL of the
//! document that made it as that document has it now, with its fragment, also `file:`,
//! `about:blank` and `about:srcdoc` (measured, cases `referrer-about-blank*`).
//!
//! For a navigation, the source is the document that started it: the parent for `srcdoc`
//! and for a change of the `src` attribute (the container's node document, also when a
//! script of another frame sets it), the document itself for a link, a form, a write to
//! its own `location`, and a reload, and the document of the script for a write to the
//! `location` of another frame (measured, cases `referrer-*`). The value follows the target:
//!
//! - a target of the source's origin gets the URL of the source without fragment and
//!   credentials;
//! - an `http:` target that is not potentially trustworthy gets nothing from a source that
//!   is (the spec; the probe has no `https:` page);
//! - another target (a `data:` document too) gets the origin of the source and `/`;
//! - `srcdoc` and `about:blank` get the origin and `/` also when they are of the same origin;
//! - a source with an opaque origin (`data:`, `file:`, `about:blank` in a reload, a sandbox)
//!   gets nothing.
//!
//! That is the default policy. Where swb sends the `Referer` header
//! ([`swb_net::SENDS_REFERRER`]), the policies of the document (`Referrer-Policy`,
//! `<meta name=referrer>`) and of the element (`referrerpolicy`, `rel=noreferrer`) rule the
//! property too.

use std::sync::Arc;

use swb_dom::{Document, NodeId, local_name};
use swb_net::{Origin, ReferrerPolicy, Url};

/// The document that starts a navigation: its origin, which the request carries as its
/// initiator, the URL that gives it that origin, which is the source of the referrer
/// (`about:blank` for none), and its policy or that of the link.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Initiator {
    pub(crate) origin: Origin,
    pub(crate) url: Url,
    pub(crate) policy: ReferrerPolicy,
    /// The part of the HTTP cache that the requests of the document use
    /// ([`swb_net::Request::partition`]).
    pub(crate) partition: Option<Arc<str>>,
}

impl Initiator {
    /// The policy of a link counts more than that of its document.
    #[must_use]
    pub(crate) fn with_policy(mut self, policy: Option<ReferrerPolicy>) -> Initiator {
        self.policy = policy.unwrap_or(self.policy);
        self
    }

    /// Makes `request` one of this document.
    pub(crate) fn sign(&self, request: &mut swb_net::Request) {
        request.initiator = Some(self.origin.clone());
        request.set_client(self.source(), self.policy);
        request.partition.clone_from(&self.partition);
    }

    /// The source of the `Referer` header: a document with an opaque origin has none.
    fn source(&self) -> Option<Url> {
        self.origin.is_tuple().then(|| self.url.clone())
    }

    /// `document.referrer` of the page at `target`.
    pub(crate) fn referrer(&self, target: &Url) -> String {
        self.source()
            .filter(|_| swb_net::SENDS_REFERRER)
            .and_then(|source| swb_net::referrer_for(&source, self.policy, target))
            .unwrap_or_default()
    }
}

/// The policy that the element `node` sets for its request: `rel=noreferrer` of a link or
/// form, or `referrerpolicy`.
pub(crate) fn element_policy(dom: &Document, node: NodeId) -> Option<ReferrerPolicy> {
    let element = dom.element(node)?;
    let form = element.is_html_named(&local_name!("form"));
    let link = element.is_html_named(&local_name!("a"));
    if form || link || element.is_html_named(&local_name!("area")) {
        let rel = element.attr("rel").unwrap_or_default();
        let mut tokens = rel.split_ascii_whitespace();
        if tokens.any(|token| token.eq_ignore_ascii_case("noreferrer")) {
            return Some(ReferrerPolicy::NoReferrer);
        }
        if form {
            return None;
        }
    }
    ReferrerPolicy::parse(element.attr("referrerpolicy")?)
}

/// The policy of the last `<meta name="referrer">` of the document.
pub(crate) fn meta_policy(dom: &Document) -> Option<ReferrerPolicy> {
    dom.descendants(NodeId::DOCUMENT)
        .filter_map(|node| dom.element(node))
        .filter(|e| e.is_html_named(&local_name!("meta")))
        .filter(|e| {
            e.attr("name")
                .is_some_and(|name| name.eq_ignore_ascii_case("referrer"))
        })
        .filter_map(|e| ReferrerPolicy::parse_meta(e.attr("content")?))
        .last()
}

/// What the document that a navigation commits, and that gets the referrer, is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Target<'a> {
    /// A document of a URL from the network (or `data:`).
    Url(&'a Url),
    /// An `about:blank` document.
    Blank,
    /// An `about:srcdoc` document.
    Srcdoc,
}

/// The `document.referrer` of a document of `target` navigated by the document at `source`
/// (the URL that gives it its origin; ADR 0031 section 3).
pub(crate) fn referrer(source: &Url, target: Target<'_>) -> String {
    let origin = source.origin();
    if !origin.is_tuple() {
        return String::new();
    }
    match target {
        Target::Url(url) if url.origin() == origin => {
            let mut url = without_credentials(source);
            url.set_fragment(None);
            url.to_string()
        }
        Target::Url(url) if swb_net::is_downgrade(source, url) => String::new(),
        _ => format!("{}/", origin.ascii_serialization()),
    }
}

/// The `document.referrer` of the initial `about:blank` document that the document at
/// `creator` makes for a frame of its own origin. A `data:` URL holds a document, and it
/// gives nothing (Chromium gives it: a departure, ADR 0031 "Done (feature 14b)").
pub(crate) fn initial_referrer(creator: &Url) -> String {
    match creator.scheme() {
        "http" | "https" | "file" | "about" => without_credentials(creator).to_string(),
        _ => String::new(),
    }
}

/// `url` without its credentials (Referrer Policy "strip url for use as a referrer").
fn without_credentials(url: &Url) -> Url {
    let mut url = url.clone();
    // A URL that cannot have credentials has none to remove.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn same_origin_gets_the_stripped_url() {
        let source = url("http://user:pw@a.test:8000/p/q.html?x=1#frag");
        let target = url("http://a.test:8000/other");
        assert_eq!(
            referrer(&source, Target::Url(&target)),
            "http://a.test:8000/p/q.html?x=1"
        );
    }

    #[test]
    fn the_initial_document_gets_the_url_of_its_creator_with_the_fragment() {
        for (creator, want) in [
            (
                "http://user:pw@a.test:8000/p/q.html?x=1#frag",
                "http://a.test:8000/p/q.html?x=1#frag",
            ),
            ("https://a.test/#f", "https://a.test/#f"),
            ("file:///tmp/a.html#f", "file:///tmp/a.html#f"),
            ("about:blank", "about:blank"),
            ("about:srcdoc", "about:srcdoc"),
            ("data:text/html,secret", ""),
            ("blob:http://a.test/1", ""),
        ] {
            assert_eq!(initial_referrer(&url(creator)), want, "{creator}");
        }
    }

    #[test]
    fn a_navigation_to_about_blank_gets_the_origin_of_any_source() {
        for source in [
            "http://a.test:8000/p/q.html?secret=1#frag",
            "http://user:pw@a.test:8000/p/q.html",
        ] {
            assert_eq!(referrer(&url(source), Target::Blank), "http://a.test:8000/");
        }
        assert_eq!(referrer(&url("about:blank"), Target::Blank), "");
    }

    /// Referrer Policy, `strict-origin-when-cross-origin`: nothing for a downgrade.
    #[test]
    fn a_downgrade_gets_nothing() {
        let source = url("https://a.test/p?x=1");
        for (target, want) in [
            ("http://b.test/", ""),
            ("http://a.test/", ""),
            ("https://b.test/", "https://a.test/"),
            ("https://a.test/other", "https://a.test/p?x=1"),
            ("http://localhost:8000/", "https://a.test/"),
            ("http://b.localhost:8000/", "https://a.test/"),
            ("http://127.0.0.1:8000/", "https://a.test/"),
            ("data:text/html,x", "https://a.test/"),
        ] {
            assert_eq!(
                referrer(&source, Target::Url(&url(target))),
                want,
                "{target}"
            );
        }
        assert_eq!(referrer(&source, Target::Blank), "https://a.test/");
        assert_eq!(referrer(&source, Target::Srcdoc), "https://a.test/");
        assert_eq!(
            referrer(&url("http://a.test/p"), Target::Url(&url("http://b.test/"))),
            "http://a.test/"
        );
    }

    #[test]
    fn another_origin_gets_the_origin() {
        let source = url("http://a.test:8000/p/q.html?x=1#frag");
        for target in [
            "http://a.test:8001/",
            "https://a.test:8000/",
            "http://b.test:8000/",
        ] {
            assert_eq!(
                referrer(&source, Target::Url(&url(target))),
                "http://a.test:8000/"
            );
        }
        assert_eq!(
            referrer(&source, Target::Url(&url("data:text/html,x"))),
            "http://a.test:8000/"
        );
        assert_eq!(referrer(&source, Target::Srcdoc), "http://a.test:8000/");
    }

    #[test]
    fn an_opaque_source_gets_nothing() {
        let file = url("file:///tmp/a.html");
        assert_eq!(referrer(&file, Target::Srcdoc), "");
        assert_eq!(referrer(&file, Target::Blank), "");
        assert_eq!(referrer(&file, Target::Url(&url("data:text/html,x"))), "");
        let data = url("data:text/html,x");
        assert_eq!(referrer(&data, Target::Srcdoc), "");
        assert_eq!(referrer(&data, Target::Blank), "");
    }
}
