//! Replay routes: some requests of a replayed page go to a local server (M16
//! step 3c, docs/testing.md "The station page, the routes and the offline
//! replay").
//!
//! A fixture cannot hold a live stream (a body without an end), so the
//! Chromium replay tool has `--live-route REGEX=URL`
//! (`tools/swbtools/replay.py`): a request whose URL matches the expression is
//! sent to `URL` instead, a local server such as `swbtools live-serve`. This
//! module is swb's side, the same form for the same pages: `swb --replay DIR
//! --replay-route REGEX=URL`.
//!
//! Only the loopback is a target (`127.0.0.1`, `localhost`, `[::1]`, and only
//! `http:`), so that a route can never send a request of a replayed page to
//! the network. The routed request keeps its method, headers, body and
//! destination; the answer keeps the URL of the request that the page made, as
//! if the station had answered it. The first rule that matches decides.
//!
//! A routed request uses a network fetcher of its own, with its own cookie
//! jar (and the proxy of the environment): the page's cookies are not sent to
//! the local server, and its `Set-Cookie` headers do not reach the page's jar
//! ([`Fetcher::cookie_jar`] is the jar of the fetcher inside). That is enough
//! for the routes' use: a station stream carries no cookies, and the page's
//! cookies belong to the recorded hosts, not to the local server. A redirect
//! that the local server answers passes to the caller as it is (status and
//! `Location`, with the URL of the page's request); the loader then follows it
//! through this fetcher again, so a redirect to another host goes to the
//! replay, not to the network.
//!
//! Bounds: at most [`MAX_ROUTES`] rules, a pattern of at most
//! [`MAX_PATTERN_BYTES`] bytes, and the matching bounds of the slow replay
//! rules (`slow::url_matches`).

use std::net::IpAddr;
use std::sync::Arc;

use swb_js_regexp::{Flags, Regex};
use swb_js_text::String16;
use thiserror::Error;
use url::{Host, Url};

use crate::cookies::CookieJar;
use crate::error::NetError;
use crate::fetch::{Fetcher, StreamResponse};
use crate::network::NetworkFetcher;
use crate::request::Request;
use crate::response::Response;
use crate::slow::{SlowRules, url_matches};

/// The most rules in one list.
const MAX_ROUTES: usize = 16;

/// The longest pattern of a rule, in bytes.
const MAX_PATTERN_BYTES: usize = 1024;

/// A rule that does not parse.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RouteError {
    /// The text is not `REGEX=http://HOST:PORT/PATH` with a pattern.
    #[error("{0:?}: expected REGEX=http://127.0.0.1:PORT/PATH")]
    Form(String),
    /// The target is not an `http:` URL of the loopback.
    #[error(
        "{0:?}: the target must be an http: URL of a loopback address (127.0.0.0/8, \
         localhost or [::1])"
    )]
    NotLocal(String),
    /// The pattern is too long or does not compile.
    #[error("{rule:?}: bad regular expression: {reason}")]
    BadPattern {
        /// The rule text.
        rule: String,
        /// Why.
        reason: String,
    },
    /// More than [`MAX_ROUTES`] rules.
    #[error("at most {MAX_ROUTES} routes")]
    TooMany,
}

/// One route: the requests whose URL matches `regex` go to `target`.
#[derive(Clone)]
pub struct ReplayRoute {
    regex: Regex,
    target: Url,
}

impl std::fmt::Debug for ReplayRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayRoute")
            .field("target", &self.target.as_str())
            .finish_non_exhaustive()
    }
}

impl ReplayRoute {
    /// Parses `REGEX=URL`: the URL starts at the first `=http` (the pattern
    /// may have `=` before it, as in the replay tool's `parse_live_route`).
    /// The URL must be an `http:` URL of the loopback.
    pub fn parse(text: &str) -> Result<ReplayRoute, RouteError> {
        let form = || RouteError::Form(text.to_owned());
        let (pattern, rest) = text.split_once("=http").ok_or_else(form)?;
        if pattern.is_empty() {
            return Err(form());
        }
        let target = Url::parse(&format!("http{rest}")).map_err(|_| form())?;
        let local = target.scheme() == "http"
            && match target.host() {
                Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
                Some(Host::Ipv4(address)) => IpAddr::V4(address).is_loopback(),
                Some(Host::Ipv6(address)) => IpAddr::V6(address).is_loopback(),
                None => false,
            };
        if !local {
            return Err(RouteError::NotLocal(text.to_owned()));
        }
        let bad_pattern = |reason: String| RouteError::BadPattern {
            rule: text.to_owned(),
            reason,
        };
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(bad_pattern(format!(
                "the pattern is longer than {MAX_PATTERN_BYTES} bytes"
            )));
        }
        let units = String16::from(pattern);
        let regex = Regex::new(units.as_str16(), Flags::empty())
            .map_err(|error| bad_pattern(error.to_string()))?;
        Ok(ReplayRoute { regex, target })
    }

    /// The URL that the requests of this route go to.
    pub fn target(&self) -> &Url {
        &self.target
    }

    /// True if the pattern is found in `url` (without its fragment).
    fn matches(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let text = url.as_str();
        let text = text.split_once('#').map_or(text, |(before, _)| before);
        url_matches(&self.regex, text)
    }
}

/// A fetcher that sends the requests that match a [`ReplayRoute`] to a local
/// server and passes every other request to the fetcher inside.
pub struct RouteFetcher {
    inner: Arc<dyn Fetcher>,
    routes: Vec<ReplayRoute>,
    network: NetworkFetcher,
}

impl RouteFetcher {
    /// Wraps `inner`. The routed requests go through a network fetcher of
    /// their own (the loopback only: [`ReplayRoute::parse`] checks the targets).
    pub fn new(
        inner: Arc<dyn Fetcher>,
        routes: Vec<ReplayRoute>,
    ) -> Result<RouteFetcher, RouteError> {
        RouteFetcher::with_network(inner, routes, NetworkFetcher::new())
    }

    fn with_network(
        inner: Arc<dyn Fetcher>,
        routes: Vec<ReplayRoute>,
        network: NetworkFetcher,
    ) -> Result<RouteFetcher, RouteError> {
        if routes.len() > MAX_ROUTES {
            return Err(RouteError::TooMany);
        }
        Ok(RouteFetcher {
            inner,
            routes,
            network,
        })
    }

    /// Parses the text of each route ([`ReplayRoute::parse`]).
    pub fn parse_all<S: AsRef<str>>(texts: &[S]) -> Result<Vec<ReplayRoute>, RouteError> {
        if texts.len() > MAX_ROUTES {
            return Err(RouteError::TooMany);
        }
        texts
            .iter()
            .map(|text| ReplayRoute::parse(text.as_ref()))
            .collect()
    }

    /// The request that goes to the target of the first route that matches,
    /// or `None`.
    fn routed(&self, request: &Request) -> Option<Request> {
        let route = self.routes.iter().find(|r| r.matches(&request.url))?;
        log::info!(
            "routed {} {} to {}",
            request.method,
            request.url,
            route.target
        );
        let mut routed = request.clone();
        routed.url = route.target.clone();
        Some(routed)
    }
}

impl Fetcher for RouteFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let Some(routed) = self.routed(request) else {
            return self.inner.fetch(request);
        };
        let mut response = self.network.fetch(&routed)?;
        response.url = request.url.clone();
        Ok(response)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        let Some(routed) = self.routed(request) else {
            return self.inner.fetch_stream(request);
        };
        let mut streamed = self.network.fetch_stream(&routed)?;
        streamed.head.url = request.url.clone();
        Ok(streamed)
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        self.inner.cookie_jar()
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        self.inner.slow_rules()
    }

    fn socket_dialer(&self) -> Option<&crate::SocketDialer> {
        self.inner.socket_dialer()
    }

    fn http_cache(&self) -> Option<&crate::HttpCache> {
        self.inner.http_cache()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("a test URL")
    }

    #[test]
    fn a_route_is_a_pattern_and_a_local_url() {
        let route =
            ReplayRoute::parse(r"strm\d+\.1\.fm/=http://127.0.0.1:5000/stream?a=1").expect("ok");
        assert_eq!(route.target().as_str(), "http://127.0.0.1:5000/stream?a=1");
        assert!(route.matches(&url("https://strm112.1.fm/chilloutlounge_mobile_mp3")));
        assert!(!route.matches(&url("https://www.1.fm/station")));
        // Not an http request: no match, whatever the pattern.
        assert!(!route.matches(&url("data:text/plain,strm1.1.fm/")));
        // A pattern with `=` before the target.
        let route = ReplayRoute::parse("a=b=http://localhost:9/x").expect("ok");
        assert!(route.matches(&url("https://h.test/a=b")));
        ReplayRoute::parse("x=http://[::1]:9/").expect("the IPv6 loopback");
    }

    #[test]
    fn only_the_loopback_is_a_target() {
        for text in [
            "a=http://example.test/",
            "a=http://192.0.2.1:80/",
            "a=http://127.0.0.1.example.test/",
            "a=https://127.0.0.1/",
        ] {
            let error = ReplayRoute::parse(text).expect_err(text);
            assert!(
                matches!(error, RouteError::NotLocal(_) | RouteError::Form(_)),
                "{text}: {error}"
            );
        }
        assert!(matches!(
            ReplayRoute::parse("a=http://example.test/"),
            Err(RouteError::NotLocal(_))
        ));
    }

    /// The fetcher inside: every URL answers `inner` with status 200.
    struct Inner;

    impl Fetcher for Inner {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: crate::headers::Headers::default(),
                body: b"inner".to_vec(),
                redirected: false,
            })
        }
    }

    #[test]
    fn a_routed_request_goes_to_the_local_server_and_keeps_its_url() {
        use crate::request::Destination;
        use crate::test_server::{Route as ServerRoute, TestServer};
        use std::io::Read;

        let server = TestServer::start(vec![(
            "/live",
            ServerRoute::bytes(b"stream bytes".to_vec()).without_ranges(),
        )]);
        let target = server.url("/live");
        let routes =
            vec![ReplayRoute::parse(&format!(r"strm\d+\.test/={target}")).expect("a route")];
        let fetcher =
            RouteFetcher::with_network(Arc::new(Inner), routes, NetworkFetcher::without_proxy())
                .expect("a fetcher");

        let station = url("https://strm112.test/chill?x=1");
        let streamed = fetcher
            .fetch_stream(&Request::get(station.clone(), Destination::Audio))
            .expect("the stream");
        assert_eq!((streamed.head.status, &streamed.head.url), (200, &station));
        let mut body = Vec::new();
        streamed
            .body
            .take(100)
            .read_to_end(&mut body)
            .expect("body");
        assert_eq!(body, b"stream bytes");
        let whole = fetcher
            .fetch(&Request::get(station.clone(), Destination::Audio))
            .expect("fetch");
        assert_eq!(
            (whole.body.as_slice(), &whole.url),
            (&b"stream bytes"[..], &station)
        );
        assert_eq!(server.requests().len(), 2);

        // Another URL goes to the fetcher inside, not to the server.
        let page = fetcher
            .fetch(&Request::get(
                url("https://www.test/page"),
                Destination::Document,
            ))
            .expect("page");
        assert_eq!(page.body, b"inner");
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn a_redirect_to_another_host_does_not_reach_the_network() {
        use crate::request::Destination;
        use crate::test_server::{Route as ServerRoute, TestServer};

        let server = TestServer::start(vec![(
            "/live",
            ServerRoute::redirect("http://example.test/"),
        )]);
        let routes = vec![
            ReplayRoute::parse(&format!(r"strm\d+\.test/={}", server.url("/live"))).expect("route"),
        ];
        let fetcher =
            RouteFetcher::with_network(Arc::new(Inner), routes, NetworkFetcher::without_proxy())
                .expect("a fetcher");

        // The routed fetch gives the 302 to the caller, with the page's URL; it makes no
        // connection to the other host (`example.test` does not resolve: a connection
        // would be an error, not a 302) and one request reaches the local server.
        let station = url("https://strm112.test/chill");
        let response = fetcher
            .fetch(&Request::get(station.clone(), Destination::Document))
            .expect("the 302 reaches the caller");
        assert_eq!((response.status, &response.url), (302, &station));
        assert_eq!(
            response.headers.get("location"),
            Some("http://example.test/")
        );
        assert_eq!(server.requests().len(), 1);

        // The loader follows the redirect through the fetcher: the other host's URL does
        // not match a route, so the fetcher inside answers it.
        let followed = crate::fetch_following_redirects(
            &fetcher,
            Request::get(station, Destination::Document),
        )
        .expect("followed");
        assert_eq!(followed.body, b"inner");
        assert_eq!(followed.url, url("http://example.test/"));
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn bad_texts_are_errors() {
        for text in [
            "",
            "no-url",
            "=http://127.0.0.1/",
            "(=http://127.0.0.1/",
            "a=http://",
        ] {
            assert!(ReplayRoute::parse(text).is_err(), "{text}");
        }
        let long = format!("{}=http://127.0.0.1/", "a".repeat(MAX_PATTERN_BYTES + 1));
        assert!(ReplayRoute::parse(&long).is_err());
        let many = vec!["a=http://127.0.0.1/"; MAX_ROUTES + 1];
        assert_eq!(
            RouteFetcher::parse_all(&many).unwrap_err(),
            RouteError::TooMany
        );
    }
}
