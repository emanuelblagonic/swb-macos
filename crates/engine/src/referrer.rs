//! The referrer sources and policies of documents (Referrer Policy,
//! <https://w3c.github.io/webappsec-referrer-policy/>; ADR 0031 section 3 and "Done
//! (feature 14b)", ADR 0064). [`Initiator`] is the document that makes a request: its
//! [`Initiator::sign`] is the one place where requests of documents, workers, media and
//! navigations get their origin, source and policy. [`CssSources`] remembers which style
//! sheet a `url()` in CSS comes from, [`element_policy`] and [`meta_policy`] read the
//! policies that markup sets, and [`document_referrer`] and [`about_referrer`] give
//! `document.referrer`.
//!
//! ## `document.referrer` of frame documents
//!
//! The default policy is `strict-origin-when-cross-origin`. The initial `about:blank` document of a frame is no navigation: it has the URL of the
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
//! That is the default policy. The policies of the document (`Referrer-Policy`,
//! `<meta name=referrer>`) and of the element (`referrerpolicy`, `rel=noreferrer`) rule the
//! property too, and the `Referer` header of the requests (ADR 0064).

use std::collections::HashMap;
use std::sync::Arc;

use swb_css::Token;
use swb_dom::{Document, NodeId, local_name};
use swb_net::{Origin, ReferrerPolicy, Url};

/// The most URLs of external style sheets that a document remembers (a hostile sheet can
/// name millions).
const MAX_CSS_SOURCES: usize = 20_000;

/// The sheet that a URL in CSS comes from: the referrer of the request for a font or an
/// image of a style sheet is the URL of the sheet, under the policy of its
/// `Referrer-Policy` header, and the default one without it (measured in Chromium 148,
/// cases `referrer-sheet-header-*`: the policy of the document does not count there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CssSource {
    /// The URL of the sheet.
    pub(crate) sheet: Url,
    /// The policy of the sheet's response.
    pub(crate) policy: ReferrerPolicy,
}

/// The URLs that the external style sheets of a document name, with the sheet of each
/// (the first sheet that names a URL). The style engine resolves `url()` and hands over
/// absolute URLs only, so the sheet's text is scanned when it arrives.
#[derive(Debug, Default)]
pub(crate) struct CssSources {
    urls: HashMap<Url, CssSource>,
    /// The policies of the sheets whose responses had one.
    policies: HashMap<Url, ReferrerPolicy>,
}

impl CssSources {
    /// Notes the `url()` values of `css`, a style sheet at `sheet`.
    pub(crate) fn note(&mut self, css: &str, sheet: &Url, policy: Option<ReferrerPolicy>) {
        if let Some(policy) = policy {
            self.policies.insert(sheet.clone(), policy);
        }
        let source = CssSource {
            sheet: sheet.clone(),
            policy: policy.unwrap_or_default(),
        };
        let tokens = swb_css::tokenize(css);
        let mut tokens = tokens.iter();
        while let Some(token) = tokens.next() {
            let text = match token {
                Token::Url(text) => text,
                Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                    match tokens.by_ref().find(|t| **t != Token::Whitespace) {
                        Some(Token::String(text)) => text,
                        _ => continue,
                    }
                }
                _ => continue,
            };
            if self.urls.len() >= MAX_CSS_SOURCES {
                return;
            }
            if let Ok(url) = sheet.join(text) {
                self.urls.entry(url).or_insert_with(|| source.clone());
            }
        }
    }

    /// The policy of the response with the sheet at `sheet`, if it had one.
    pub(crate) fn policy_of(&self, sheet: &Url) -> Option<ReferrerPolicy> {
        self.policies.get(sheet).copied()
    }

    /// The sheet that names `url`, if an external sheet does.
    pub(crate) fn get(&self, url: &Url) -> Option<&CssSource> {
        self.urls.get(url)
    }

    /// Sets the referrer of `request`, a request for a URL of CSS: the sheet and its
    /// policy, if a sheet names the URL; else the request is the document's with the
    /// default policy (the `<meta name=referrer>` and the header of the document do not count
    /// for the URLs of a style, measured: cases `referrer-style-inline-*`).
    pub(crate) fn apply(&self, request: &mut swb_net::Request) {
        if let Some(source) = self.get(&request.url) {
            request.referrer = swb_net::ReferrerSource::Url(source.sheet.clone());
            request.referrer_policy = Some(source.policy);
        } else {
            request.referrer_policy = Some(ReferrerPolicy::default());
        }
    }
}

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
            .and_then(|source| swb_net::referrer_for(&source, self.policy, target))
            .unwrap_or_default()
    }
}

/// The policy that the element `node` sets for its request: `rel=noreferrer` of a link, or
/// `referrerpolicy`. A form has neither: its `rel` and `referrerpolicy` change nothing in
/// Chromium 148 (measured, cases `referrer-nav-form-noreferrer*` and
/// `referrer-nav-form-referrerpolicy-attr`), although HTML names `noreferrer` for forms.
pub(crate) fn element_policy(dom: &Document, node: NodeId) -> Option<ReferrerPolicy> {
    let element = dom.element(node)?;
    if element.is_html_named(&local_name!("form")) {
        return None;
    }
    if element.is_html_named(&local_name!("a")) || element.is_html_named(&local_name!("area")) {
        let rel = element.attr("rel").unwrap_or_default();
        let mut tokens = rel.split_ascii_whitespace();
        if tokens.any(|token| token.eq_ignore_ascii_case("noreferrer")) {
            return Some(ReferrerPolicy::NoReferrer);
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

/// What the last hop of a request tells about `document.referrer` of the document that it
/// commits (Referrer Policy, "set the referrer of the document"): its `Referer` header, or
/// the empty string for a hop without one. `None` for a request that sent no hop: the
/// document computes its referrer then ([`Initiator::referrer`], [`about_referrer`]).
pub(crate) fn document_referrer(sent: swb_net::Sent) -> Option<String> {
    match sent {
        swb_net::Sent::Header(header) => Some(header),
        swb_net::Sent::NoHeader => Some(String::new()),
        swb_net::Sent::NoHop => None,
    }
}

/// The `document.referrer` of an `about:blank` or `about:srcdoc` document that the document
/// at `source` (the URL that gives it its origin) navigated: the origin of `source`, also
/// from `https:`, and nothing from an opaque origin (ADR 0031 section 3). A document of any
/// other URL gets the `Referer` of its request ([`document_referrer`]), or
/// [`Initiator::referrer`] without one.
pub(crate) fn about_referrer(source: &Url) -> String {
    swb_net::referrer_origin(source).unwrap_or_default()
}

/// The `document.referrer` of the initial `about:blank` document that the document at
/// `creator` makes for a frame of its own origin. A `data:` URL holds a document, and it
/// gives nothing (Chromium gives it: a departure, ADR 0031 "Done (feature 14b)").
pub(crate) fn initial_referrer(creator: &Url) -> String {
    match creator.scheme() {
        "http" | "https" | "file" | "about" => swb_net::without_credentials(creator).to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_sheet_names_the_urls_of_its_requests() {
        let sheet = url("http://a.test/css/s.css");
        let mut sources = CssSources::default();
        sources.note(
            "@import 'x.css'; a { background: url(i.png) } \
             @font-face { src: url(\"../f.woff\") format('woff'), URL( 'g.woff' ) }",
            &sheet,
            Some(ReferrerPolicy::Origin),
        );
        sources.note(
            "b { background: url(i.png) }",
            &url("http://a.test/other.css"),
            None,
        );
        let first = CssSource {
            sheet: sheet.clone(),
            policy: ReferrerPolicy::Origin,
        };
        // The first sheet that names a URL keeps it.
        assert_eq!(sources.get(&url("http://a.test/css/i.png")), Some(&first));
        assert_eq!(sources.get(&url("http://a.test/f.woff")), Some(&first));
        assert_eq!(sources.get(&url("http://a.test/css/g.woff")), Some(&first));
        assert_eq!(sources.get(&url("http://a.test/css/x.css")), None);
        let mut request =
            swb_net::Request::get(url("http://a.test/f.woff"), swb_net::Destination::Font);
        sources.apply(&mut request);
        assert_eq!(request.referrer, swb_net::ReferrerSource::Url(sheet));
        assert_eq!(request.referrer_policy, Some(ReferrerPolicy::Origin));
    }

    #[test]
    fn a_sheet_without_a_header_has_the_default_policy() {
        let mut sources = CssSources::default();
        sources.note(
            "a { background: url(i.png) }",
            &url("http://a.test/s.css"),
            None,
        );
        let source = sources.get(&url("http://a.test/i.png")).unwrap();
        assert_eq!(source.policy, ReferrerPolicy::default());
    }

    #[test]
    fn the_urls_of_a_hostile_sheet_are_limited() {
        let sheet = url("http://a.test/s.css");
        let mut css = String::new();
        for n in 0..MAX_CSS_SOURCES + 10 {
            let _ = write!(css, "a {{ background: url(i{n}.png) }}");
        }
        let mut sources = CssSources::default();
        sources.note(&css, &sheet, None);
        assert_eq!(sources.urls.len(), MAX_CSS_SOURCES);
    }

    #[test]
    fn links_and_elements_set_the_policy_of_their_requests() {
        let dom = swb_dom::parse_html(
            "<a id=a rel='x NoReferrer'></a><a id=b referrerpolicy=Origin></a>\
             <form id=f rel=noreferrer referrerpolicy=origin></form>\
             <img id=i referrerpolicy=bogus><a id=c rel=noreferrer referrerpolicy=origin></a>\
             <meta name=Referrer content=never><meta name=referrer content=bogus>",
        );
        let id = |name: &str| dom.element_by_id(name).unwrap();
        assert_eq!(
            element_policy(&dom, id("a")),
            Some(ReferrerPolicy::NoReferrer)
        );
        assert_eq!(element_policy(&dom, id("b")), Some(ReferrerPolicy::Origin));
        // A form has neither (measured in Chromium 148).
        assert_eq!(element_policy(&dom, id("f")), None);
        assert_eq!(element_policy(&dom, id("i")), None);
        assert_eq!(
            element_policy(&dom, id("c")),
            Some(ReferrerPolicy::NoReferrer)
        );
        // The last valid meta element counts.
        assert_eq!(meta_policy(&dom), Some(ReferrerPolicy::NoReferrer));
    }

    /// `document.referrer` of a document at `target` that a document at `source` with the
    /// default policy navigated, without a request (`data:`).
    fn by_default(source: &Url, target: &str) -> String {
        let initiator = Initiator {
            origin: source.origin(),
            url: source.clone(),
            policy: ReferrerPolicy::default(),
            partition: None,
        };
        initiator.referrer(&url(target))
    }

    #[test]
    fn same_origin_gets_the_stripped_url() {
        let source = url("http://user:pw@a.test:8000/p/q.html?x=1#frag");
        assert_eq!(
            by_default(&source, "http://a.test:8000/other"),
            "http://a.test:8000/p/q.html?x=1"
        );
    }

    #[test]
    fn a_long_url_gives_its_origin() {
        let source = url(&format!("http://a.test/{}", "x".repeat(5000)));
        assert_eq!(by_default(&source, "http://a.test/"), "http://a.test/");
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
    fn the_last_hop_decides_the_referrer_of_the_document() {
        use swb_net::Sent;
        assert_eq!(document_referrer(Sent::NoHop), None);
        assert_eq!(document_referrer(Sent::NoHeader), Some(String::new()));
        assert_eq!(
            document_referrer(Sent::Header("http://a.test/".into())),
            Some("http://a.test/".into())
        );
    }

    #[test]
    fn a_navigation_to_about_blank_gets_the_origin_of_any_source() {
        for source in [
            "http://a.test:8000/p/q.html?secret=1#frag",
            "http://user:pw@a.test:8000/p/q.html",
        ] {
            assert_eq!(about_referrer(&url(source)), "http://a.test:8000/");
        }
        assert_eq!(about_referrer(&url("about:blank")), "");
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
            assert_eq!(by_default(&source, target), want, "{target}");
        }
        assert_eq!(about_referrer(&source), "https://a.test/");
        assert_eq!(
            by_default(&url("http://a.test/p"), "http://b.test/"),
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
            "data:text/html,x",
        ] {
            assert_eq!(
                by_default(&source, target),
                "http://a.test:8000/",
                "{target}"
            );
        }
        assert_eq!(about_referrer(&source), "http://a.test:8000/");
    }

    #[test]
    fn an_opaque_source_gets_nothing() {
        let file = url("file:///tmp/a.html");
        assert_eq!(about_referrer(&file), "");
        assert_eq!(by_default(&file, "data:text/html,x"), "");
        assert_eq!(about_referrer(&url("data:text/html,x")), "");
    }
}
