//! The [`Fetcher`] trait and redirect handling.
//!
//! Redirects follow <https://fetch.spec.whatwg.org/#http-redirect-fetch>.

use std::sync::Arc;

use url::Url;

use crate::cache::HttpCache;
use crate::cookies::CookieJar;
use crate::error::NetError;
use crate::referrer::ReferrerPolicy;
use crate::request::{Method, Request};
use crate::response::Response;
use crate::slow::SlowRules;
use crate::websocket::SocketDialer;

/// The maximum number of redirects for one request.
///
/// <https://fetch.spec.whatwg.org/#http-redirect-fetch>, step 8.
pub(crate) const MAX_REDIRECTS: usize = 20;

/// Request headers that describe the body. They are removed when a redirect
/// changes the method to `GET`.
///
/// <https://fetch.spec.whatwg.org/#request-body-header-name>
const REQUEST_BODY_HEADER_NAMES: [&str; 4] = [
    "content-encoding",
    "content-language",
    "content-location",
    "content-type",
];

/// Performs one request/response exchange.
///
/// A fetcher does not follow redirects: it returns 3xx responses as they
/// are. Use [`fetch_following_redirects`] for that. HTTP error statuses are
/// responses, not errors. The returned [`Response::url`] is the request URL.
pub trait Fetcher: Send + Sync {
    /// Fetches the resource for `request`.
    fn fetch(&self, request: &Request) -> Result<Response, NetError>;

    /// Like [`Fetcher::fetch`], but the body is a reader that the caller
    /// reads at its own pace and drops when it has enough, without the
    /// limits on the size of a body (M14 feature 4, the media byte source).
    /// The head has an empty `body`. The default reads the whole body with
    /// [`Fetcher::fetch`]; the network and replay fetchers stream.
    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        self.fetch(request).map(StreamResponse::buffered)
    }

    /// Returns the cookie jar that the fetcher uses, if it has one. A
    /// fetcher that wraps another one returns the jar of the inner fetcher.
    fn cookie_jar(&self) -> Option<&CookieJar> {
        None
    }

    /// Returns the slow replay rules that the [`Loader`](crate::Loader)
    /// applies to the requests that it starts (M15 step 6b, [`crate::slow`]),
    /// if the fetcher carries any. A fetcher that wraps another one passes
    /// the rules of the inner fetcher, unless it is the one that has them.
    fn slow_rules(&self) -> Option<&SlowRules> {
        None
    }

    /// Returns what opens the WebSocket connections, if the fetcher has a
    /// network (ADR 0072). `None` (the default, and a replay): every
    /// connection fails at once. A fetcher that wraps another one passes the
    /// dialer of the inner fetcher.
    fn socket_dialer(&self) -> Option<&SocketDialer> {
        None
    }

    /// Returns the HTTP cache of the fetcher, if it has one. A fetcher that
    /// wraps another one passes the cache of the inner fetcher.
    fn http_cache(&self) -> Option<&HttpCache> {
        None
    }
}

/// A response whose body is read incrementally ([`Fetcher::fetch_stream`]).
pub struct StreamResponse {
    /// The status, URL and headers; `head.body` is empty.
    pub head: Response,
    /// The body. A read fails when the connection fails; a body that ends
    /// early is an error or a short body, as the transport reports it.
    pub body: Box<dyn std::io::Read + Send>,
}

impl StreamResponse {
    /// A stream over the body of a response that is in memory.
    pub fn buffered(mut response: Response) -> StreamResponse {
        let body = std::mem::take(&mut response.body);
        StreamResponse {
            head: response,
            body: Box::new(std::io::Cursor::new(body)),
        }
    }
}

impl<F: Fetcher + ?Sized> Fetcher for Arc<F> {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        (**self).fetch(request)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        (**self).fetch_stream(request)
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        (**self).cookie_jar()
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        (**self).slow_rules()
    }

    fn socket_dialer(&self) -> Option<&SocketDialer> {
        (**self).socket_dialer()
    }

    fn http_cache(&self) -> Option<&HttpCache> {
        (**self).http_cache()
    }
}

impl<F: Fetcher + ?Sized> Fetcher for Box<F> {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        (**self).fetch(request)
    }

    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        (**self).fetch_stream(request)
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        (**self).cookie_jar()
    }

    fn slow_rules(&self) -> Option<&SlowRules> {
        (**self).slow_rules()
    }

    fn socket_dialer(&self) -> Option<&SocketDialer> {
        (**self).socket_dialer()
    }

    fn http_cache(&self) -> Option<&HttpCache> {
        (**self).http_cache()
    }
}

/// Fetches `request` and follows redirects.
///
/// - 301 and 302 change a `POST` to a `GET` without a body. 303 changes any
///   method to `GET`. 307 and 308 keep the method and the body.
/// - The `Location` header is resolved against the current URL. If it has
///   no fragment, it gets the fragment of the current URL.
/// - A redirect to a scheme other than `http:` or `https:` is an error.
/// - The `Authorization` header is removed on a cross-origin redirect.
/// - At most [`MAX_REDIRECTS`] redirects are followed.
/// - A redirect status without a `Location` header is returned as the
///   response.
///
/// [`Response::url`] of the result is the final URL; [`Response::redirected`]
/// is true if a redirect was followed.
///
/// <https://fetch.spec.whatwg.org/#http-redirect-fetch>
pub fn fetch_following_redirects(
    fetcher: &dyn Fetcher,
    request: Request,
) -> Result<Response, NetError> {
    crate::cors_fetch::fetch_request(fetcher, request, &crate::cors::PreflightCache::new())
        .map(|fetched| fetched.response)
}

/// [`fetch_following_redirects`] with a body that the caller reads
/// ([`Fetcher::fetch_stream`]).
pub fn fetch_stream_following_redirects(
    fetcher: &dyn Fetcher,
    request: Request,
) -> Result<StreamResponse, NetError> {
    if let Some(response) = crate::builtin::fetch(&request) {
        return response.map(StreamResponse::buffered);
    }
    let cache = crate::cors::PreflightCache::new();
    let (fetched, body) =
        crate::cors_fetch::fetch_request_with(fetcher, request, &cache, &|request| {
            let streamed = fetcher.fetch_stream(request)?;
            Ok((streamed.head, streamed.body))
        })?;
    Ok(StreamResponse {
        head: fetched.response,
        body,
    })
}

/// Returns the redirect target of `response`, or `None` if it is not a
/// redirect.
///
/// <https://fetch.spec.whatwg.org/#concept-response-location-url>
pub(crate) fn location_url(
    current_url: &Url,
    response: &Response,
) -> Result<Option<Url>, NetError> {
    if !response.is_redirect() {
        return Ok(None);
    }
    let Some(location) = response.headers.get("location") else {
        return Ok(None);
    };
    let invalid = || NetError::InvalidRedirect {
        url: current_url.clone(),
        location: location.to_string(),
    };
    // Fetch's "extract header list values" fails for a repeated
    // single-value header; Chromium rejects differing Location values.
    if response.headers.get_all("location").any(|l| l != location) {
        return Err(invalid());
    }
    let mut url = current_url.join(location).map_err(|_| invalid())?;
    if url.fragment().is_none() {
        url.set_fragment(current_url.fragment());
    }
    Ok(Some(url))
}

/// The scheme check of "HTTP-redirect fetch": a redirect is followed only
/// to an `http:` or `https:` URL. A request with the redirect mode
/// `manual` does not follow, so it does not check (the response is an
/// opaque-redirect response whatever the scheme of `Location`).
///
/// <https://fetch.spec.whatwg.org/#http-redirect-fetch>
pub(crate) fn check_redirect_scheme(
    current_url: &Url,
    response: &Response,
    location: &Url,
) -> Result<(), NetError> {
    if matches!(location.scheme(), "http" | "https") {
        return Ok(());
    }
    Err(NetError::InvalidRedirect {
        url: current_url.clone(),
        location: response
            .headers
            .get("location")
            .unwrap_or_default()
            .to_string(),
    })
}

/// Changes `request` so that it fetches `location` after the redirect
/// `response`.
pub(crate) fn redirect_request(request: &mut Request, response: &Response, location: Url) {
    let status = response.status;
    request.fix_referrer();
    request.note_redirect();
    // Referrer Policy, "set request's referrer policy on redirect".
    if let Some(policy) = ReferrerPolicy::of_response(&response.headers) {
        request.referrer_policy = Some(policy);
    }
    let to_get = (matches!(status, 301 | 302) && request.method == Method::Post)
        || (status == 303 && !matches!(request.method, Method::Get | Method::Head));
    if to_get {
        request.method = Method::Get;
        request.body = None;
        for name in REQUEST_BODY_HEADER_NAMES {
            request.headers.remove(name);
        }
    }
    if request.url.origin() != location.origin() {
        request.headers.remove("authorization");
    }
    request.url = location;
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::headers::Headers;
    use crate::request::Destination;

    /// Answers from a map of URL to (status, location). Records requests.
    #[derive(Default)]
    struct MockFetcher {
        routes: HashMap<String, (u16, Option<String>)>,
        /// The `Referrer-Policy` header of the answer at a URL.
        policies: HashMap<String, String>,
        log: Mutex<Vec<Request>>,
    }

    impl MockFetcher {
        fn route(mut self, url: &str, status: u16, location: Option<&str>) -> Self {
            self.routes
                .insert(url.to_string(), (status, location.map(str::to_string)));
            self
        }

        fn log(&self) -> Vec<Request> {
            self.log.lock().unwrap().clone()
        }
    }

    impl Fetcher for MockFetcher {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            self.log.lock().unwrap().push(request.clone());
            let mut key = request.url.clone();
            key.set_fragment(None);
            let (status, location) = self
                .routes
                .get(key.as_str())
                .cloned()
                .unwrap_or((404, None));
            let mut headers = Headers::new();
            if let Some(location) = location {
                headers.append("Location", location);
            }
            if let Some(policy) = self.policies.get(key.as_str()) {
                headers.append("Referrer-Policy", policy);
            }
            Ok(Response {
                url: request.url.clone(),
                status,
                headers,
                body: Vec::new(),
                redirected: false,
            })
        }
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn post(target: &str) -> Request {
        let mut request = Request::post(
            url(target),
            b"a=1".to_vec(),
            "application/x-www-form-urlencoded",
            Destination::Document,
        );
        request.headers.append("Authorization", "Basic xyz");
        request
    }

    #[test]
    fn differing_location_headers_are_an_error() {
        let response = |locations: &[&str]| {
            let mut headers = Headers::new();
            for location in locations {
                headers.append("Location", *location);
            }
            Response {
                url: url("https://a.test/"),
                status: 302,
                headers,
                body: Vec::new(),
                redirected: false,
            }
        };
        let current = url("https://a.test/");
        assert!(location_url(&current, &response(&["/a", "/b"])).is_err());
        let same = location_url(&current, &response(&["/a", "/a"])).unwrap();
        assert_eq!(same.unwrap().as_str(), "https://a.test/a");
    }

    /// What the hops of a request send as `Referer`, as the last hop notes it (`SentReferrer`).
    fn referrers_of(request: Request, fetcher: &MockFetcher) -> (Vec<Option<String>>, crate::Sent) {
        let slot = Arc::new(crate::SentReferrer::default());
        let mut request = request;
        request.sent_referrer = Some(Arc::clone(&slot));
        fetch_following_redirects(fetcher, request).unwrap();
        let sent = fetcher.log().iter().map(Request::referrer_header).collect();
        (sent, slot.get())
    }

    #[test]
    fn a_redirect_does_not_bring_back_what_an_earlier_hop_took_away() {
        // The page is at https://a.test/page?x. The first hop goes to another origin and gets
        // its origin; the second goes back to the page's origin and cannot get more.
        let fetcher = MockFetcher::default()
            .route("https://b.test/r", 302, Some("https://a.test/back"))
            .route("https://a.test/back", 200, None);
        let mut request = Request::get(url("https://b.test/r"), Destination::Image);
        request.set_client(
            Some(url("https://a.test/page?x#frag")),
            ReferrerPolicy::default(),
        );
        let (sent, last) = referrers_of(request, &fetcher);
        assert_eq!(
            sent,
            [
                Some("https://a.test/".to_owned()),
                Some("https://a.test/".to_owned())
            ]
        );
        assert_eq!(last, crate::Sent::Header("https://a.test/".to_owned()));
    }

    #[test]
    fn a_redirect_can_tighten_the_policy_and_not_loosen_it() {
        let headers_for = |policy: &str| {
            let mut fetcher = MockFetcher::default();
            fetcher
                .policies
                .insert("https://a.test/1".to_owned(), policy.to_owned());
            fetcher
                .route("https://a.test/1", 302, Some("/2"))
                .route("https://a.test/2", 200, None)
        };
        let mut request = Request::get(url("https://a.test/1"), Destination::Image);
        request.set_client(Some(url("https://a.test/page")), ReferrerPolicy::UnsafeUrl);
        let (sent, _) = referrers_of(request, &headers_for("no-referrer"));
        assert_eq!(sent, [Some("https://a.test/page".to_owned()), None]);
        // A policy that is looser than the first reduction brings nothing back.
        let mut request = Request::get(url("https://a.test/1"), Destination::Image);
        request.set_client(Some(url("https://a.test/page")), ReferrerPolicy::Origin);
        let (sent, last) = referrers_of(request, &headers_for("unsafe-url"));
        assert_eq!(sent, vec![Some("https://a.test/".to_owned()); 2]);
        assert_eq!(last, crate::Sent::Header("https://a.test/".to_owned()));
    }

    #[test]
    fn no_redirect() {
        let fetcher = MockFetcher::default().route("https://a.test/", 200, None);
        let response = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/"), Destination::Document),
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert!(!response.redirected);
        assert_eq!(fetcher.log().len(), 1);
    }

    #[test]
    fn redirected_responses_are_marked() {
        // The engine uses the flag, not a comparison of URLs: a POST can
        // redirect to its own URL.
        let fetcher = MockFetcher::default().route("https://a.test/form", 303, Some("/form?done"));
        let fetcher = fetcher.route("https://a.test/form?done", 200, None);
        let request = Request::post(
            url("https://a.test/form"),
            b"a=1".to_vec(),
            "application/x-www-form-urlencoded",
            Destination::Document,
        );
        let response = fetch_following_redirects(&fetcher, request).unwrap();
        assert!(response.redirected);
    }

    #[test]
    fn relative_location_is_resolved() {
        let fetcher = MockFetcher::default()
            .route("https://a.test/dir/page", 301, Some("../other?q=1"))
            .route("https://a.test/other?q=1", 200, None);
        let response = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/dir/page"), Destination::Document),
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.url.as_str(), "https://a.test/other?q=1");
        assert!(response.redirected);
    }

    #[test]
    fn fragment_is_kept_unless_location_has_one() {
        let fetcher = MockFetcher::default()
            .route("https://a.test/1", 302, Some("/2"))
            .route("https://a.test/2", 302, Some("/3#new"))
            .route("https://a.test/3", 200, None);
        let response = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/1#old"), Destination::Document),
        )
        .unwrap();
        let urls: Vec<String> = fetcher.log().iter().map(|r| r.url.to_string()).collect();
        assert_eq!(
            urls,
            [
                "https://a.test/1#old",
                "https://a.test/2#old",
                "https://a.test/3#new"
            ]
        );
        assert_eq!(response.url.as_str(), "https://a.test/3#new");
    }

    #[test]
    fn post_becomes_get_on_301_302_303() {
        for status in [301, 302, 303] {
            let fetcher = MockFetcher::default()
                .route("https://a.test/form", status, Some("/done"))
                .route("https://a.test/done", 200, None);
            fetch_following_redirects(&fetcher, post("https://a.test/form")).unwrap();
            let log = fetcher.log();
            let second = &log[1];
            assert_eq!(second.method, Method::Get, "status {status}");
            assert_eq!(second.body, None);
            assert!(!second.headers.contains("content-type"));
            // Same origin: the Authorization header stays.
            assert!(second.headers.contains("authorization"));
        }
    }

    #[test]
    fn get_stays_get_on_301_302() {
        let fetcher = MockFetcher::default()
            .route("https://a.test/1", 301, Some("/2"))
            .route("https://a.test/2", 200, None);
        let mut request = Request::get(url("https://a.test/1"), Destination::Style);
        request.headers.append("Content-Type", "text/plain");
        fetch_following_redirects(&fetcher, request).unwrap();
        let second = &fetcher.log()[1];
        assert_eq!(second.method, Method::Get);
        // The method did not change, so the headers stay.
        assert!(second.headers.contains("content-type"));
        assert_eq!(second.destination, Destination::Style);
    }

    #[test]
    fn post_stays_post_on_307_308() {
        for status in [307, 308] {
            let fetcher = MockFetcher::default()
                .route("https://a.test/form", status, Some("https://b.test/form"))
                .route("https://b.test/form", 200, None);
            fetch_following_redirects(&fetcher, post("https://a.test/form")).unwrap();
            let second = &fetcher.log()[1];
            assert_eq!(second.method, Method::Post);
            assert_eq!(second.body.as_deref(), Some(&b"a=1"[..]));
            assert!(second.headers.contains("content-type"));
            // Cross origin: the Authorization header is removed.
            assert!(!second.headers.contains("authorization"));
        }
    }

    #[test]
    fn redirects_keep_the_initiator_and_destination() {
        let fetcher = MockFetcher::default()
            .route("https://a.test/1", 302, Some("https://b.test/2"))
            .route("https://b.test/2", 200, None);
        let initiator = Some(url("https://a.test/").origin());
        let request = Request::get(url("https://a.test/1"), Destination::Image)
            .with_initiator(initiator.clone());
        fetch_following_redirects(&fetcher, request).unwrap();
        let second = &fetcher.log()[1];
        assert_eq!(second.url.as_str(), "https://b.test/2");
        assert_eq!(second.initiator, initiator);
        assert_eq!(second.destination, Destination::Image);
    }

    #[test]
    fn redirect_without_location_is_returned() {
        let fetcher = MockFetcher::default().route("https://a.test/", 302, None);
        let response = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/"), Destination::Document),
        )
        .unwrap();
        assert_eq!(response.status, 302);
    }

    #[test]
    fn redirect_to_other_scheme_fails() {
        let fetcher = MockFetcher::default().route("https://a.test/", 302, Some("data:,x"));
        let result = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/"), Destination::Document),
        );
        assert!(matches!(result, Err(NetError::InvalidRedirect { .. })));
    }

    #[test]
    fn redirect_to_invalid_url_fails() {
        let fetcher = MockFetcher::default().route("https://a.test/", 302, Some("http://[::1"));
        let result = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/"), Destination::Document),
        );
        assert!(matches!(result, Err(NetError::InvalidRedirect { .. })));
    }

    #[test]
    fn redirect_loop_stops() {
        let fetcher = MockFetcher::default()
            .route("https://a.test/a", 302, Some("/b"))
            .route("https://a.test/b", 302, Some("/a"));
        let result = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/a"), Destination::Document),
        );
        match result {
            Err(NetError::TooManyRedirects(start)) => {
                assert_eq!(start.as_str(), "https://a.test/a");
            }
            other => panic!("unexpected result: {other:?}"),
        }
        // The first request and MAX_REDIRECTS redirects.
        assert_eq!(fetcher.log().len(), MAX_REDIRECTS + 1);
    }

    #[test]
    fn exactly_max_redirects_is_allowed() {
        let mut fetcher = MockFetcher::default();
        for i in 0..MAX_REDIRECTS {
            let from = format!("https://a.test/{i}");
            let to = format!("/{}", i + 1);
            fetcher = fetcher.route(&from, 301, Some(&to));
        }
        let last = format!("https://a.test/{MAX_REDIRECTS}");
        fetcher = fetcher.route(&last, 200, None);
        let response = fetch_following_redirects(
            &fetcher,
            Request::get(url("https://a.test/0"), Destination::Document),
        )
        .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.url.as_str(), last);
    }
}
