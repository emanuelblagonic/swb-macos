//! Requests: URL, method, headers, body, destination, initiator, and the
//! Fetch modes (request mode, credentials mode, redirect mode).

use std::fmt;
use std::sync::Arc;

use url::{Origin, Url};

use crate::budget::Reservation;
use crate::download::DownloadSlot;
use crate::fetch_metadata::SiteDistance;
use crate::head_seen::HeadSeen;
use crate::headers::Headers;
use crate::incoming::Incoming;
use crate::integrity::Integrity;
use crate::loader::{Prepare, Share};
use crate::referrer::{ReferrerPolicy, ReferrerSource, SentReferrer, referrer_for};

/// The HTTP request method.
///
/// The standard methods are variants; any other method is
/// [`Method::Other`] with the name as given. Fetch normalizes the case of
/// `DELETE`, `GET`, `HEAD`, `OPTIONS`, `POST` and `PUT` only: `patch` stays
/// `patch` and is not [`Method::Patch`] (see [`Method::parse`]).
///
/// <https://fetch.spec.whatwg.org/#concept-method>
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Method {
    /// `GET`
    Get,
    /// `HEAD`
    Head,
    /// `POST`
    Post,
    /// `PUT`
    Put,
    /// `DELETE`
    Delete,
    /// `OPTIONS`
    Options,
    /// `PATCH` (in uppercase only)
    Patch,
    /// Another method token, for example `PROPFIND` or `patch`.
    Other(String),
}

impl Method {
    /// Parses a method as `fetch()` and `Request` do: the name must be a
    /// token (RFC 9110); the case of `DELETE`, `GET`, `HEAD`, `OPTIONS`,
    /// `POST` and `PUT` is normalized to uppercase. Returns `None` if the
    /// name is not a token. The forbidden methods are not refused here (see
    /// [`Method::is_forbidden`]).
    ///
    /// <https://fetch.spec.whatwg.org/#concept-method-normalize>
    pub fn parse(name: &str) -> Option<Method> {
        if !crate::headers::is_token(name) {
            return None;
        }
        let upper = name.to_ascii_uppercase();
        Some(match upper.as_str() {
            "GET" => Method::Get,
            "HEAD" => Method::Head,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "DELETE" => Method::Delete,
            "OPTIONS" => Method::Options,
            _ if name == "PATCH" => Method::Patch,
            _ => Method::Other(name.to_owned()),
        })
    }

    /// Returns the method name as sent on the wire.
    pub fn as_str(&self) -> &str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
            Method::Options => "OPTIONS",
            Method::Patch => "PATCH",
            Method::Other(name) => name,
        }
    }

    /// Returns true for methods that do not change state on the server
    /// (`GET` and `HEAD`). Fetch calls them "safe" in "append a request
    /// `Origin` header".
    ///
    /// <https://httpwg.org/specs/rfc9110.html#safe.methods>
    pub fn is_safe(&self) -> bool {
        matches!(self, Method::Get | Method::Head)
    }

    /// Returns true for an idempotent method: a client may send the request
    /// again when it does not know whether the server received it (`GET`,
    /// `HEAD`, `OPTIONS`, `PUT`, `DELETE`; `TRACE` is refused earlier).
    ///
    /// <https://httpwg.org/specs/rfc9110.html#idempotent.methods>
    pub fn is_idempotent(&self) -> bool {
        matches!(
            self,
            Method::Get | Method::Head | Method::Options | Method::Put | Method::Delete
        )
    }

    /// Returns true for a CORS-safelisted method: `GET`, `HEAD`, `POST`.
    ///
    /// <https://fetch.spec.whatwg.org/#cors-safelisted-method>
    pub fn is_cors_safelisted(&self) -> bool {
        matches!(self, Method::Get | Method::Head | Method::Post)
    }

    /// Returns true for the forbidden methods `CONNECT`, `TRACE` and
    /// `TRACK` (compared without case).
    ///
    /// <https://fetch.spec.whatwg.org/#forbidden-method>
    pub fn is_forbidden(name: &str) -> bool {
        ["CONNECT", "TRACE", "TRACK"]
            .iter()
            .any(|m| name.eq_ignore_ascii_case(m))
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The request mode: what a cross-origin request may do.
///
/// <https://fetch.spec.whatwg.org/#concept-request-mode>
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RequestMode {
    /// A navigation: no CORS.
    Navigate,
    /// A request to another origin is a network error.
    SameOrigin,
    /// A request to another origin gets an opaque response (subresources
    /// without `crossorigin`).
    NoCors,
    /// A request to another origin needs the CORS protocol.
    Cors,
}

impl RequestMode {
    /// The name in lowercase, as `Request.mode` has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RequestMode::Navigate => "navigate",
            RequestMode::SameOrigin => "same-origin",
            RequestMode::NoCors => "no-cors",
            RequestMode::Cors => "cors",
        }
    }
}

/// When a request carries credentials (cookies).
///
/// <https://fetch.spec.whatwg.org/#concept-request-credentials-mode>
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CredentialsMode {
    /// Never.
    Omit,
    /// Only to the request's own origin.
    SameOrigin,
    /// Always.
    Include,
}

impl CredentialsMode {
    /// The name in lowercase, as `Request.credentials` has it.
    pub fn as_str(self) -> &'static str {
        match self {
            CredentialsMode::Omit => "omit",
            CredentialsMode::SameOrigin => "same-origin",
            CredentialsMode::Include => "include",
        }
    }
}

/// How a request uses the HTTP cache of its fetcher, if there is one
/// ([`HttpCache`](crate::HttpCache)).
///
/// <https://fetch.spec.whatwg.org/#concept-request-cache-mode>
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CacheMode {
    /// A fresh response answers; a stale one is validated.
    #[default]
    Default,
    /// The cache is neither read nor written.
    NoStore,
    /// The server answers, and the response is stored.
    Reload,
    /// The stored response is validated, also if it is fresh.
    NoCache,
    /// The stored response answers, also if it is stale.
    ForceCache,
    /// As `ForceCache`; without a stored response the request fails.
    OnlyIfCached,
}

/// What a request does with a redirect response.
///
/// <https://fetch.spec.whatwg.org/#concept-request-redirect-mode>
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RedirectMode {
    /// Follow it.
    Follow,
    /// A redirect is a network error.
    Error,
    /// A redirect is returned as an opaque-redirect response.
    Manual,
}

impl RedirectMode {
    /// The name in lowercase, as `Request.redirect` has it.
    pub fn as_str(self) -> &'static str {
        match self {
            RedirectMode::Follow => "follow",
            RedirectMode::Error => "error",
            RedirectMode::Manual => "manual",
        }
    }
}

/// How much a script may see of a response, for the current URL of the
/// request.
///
/// <https://fetch.spec.whatwg.org/#concept-request-response-tainting>
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tainting {
    /// Same-origin: everything.
    Basic,
    /// Cross-origin with CORS: the CORS-safelisted and exposed headers.
    Cors,
    /// Cross-origin without CORS: nothing.
    Opaque,
}

/// What the resource is for. It selects the `Accept` header, decides which
/// cookies are sent (see [`Request::initiator`]) and appears in log
/// messages.
///
/// See <https://fetch.spec.whatwg.org/#concept-request-destination>.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Destination {
    /// A top-level navigation: a page for the top-level browsing context.
    Document,
    /// The document of a frame (Fetch's `iframe`): a navigation, but
    /// cookies treat it as a subresource of the frame's parent (ADR 0031
    /// section 3).
    IFrame,
    /// A style sheet.
    Style,
    /// An image.
    Image,
    /// A web font.
    Font,
    /// A script.
    Script,
    /// A resource of a `video` element (M14).
    Video,
    /// A resource of an `audio` element (M14).
    Audio,
    /// The text track file of a `track` element (M15 step 4a).
    Track,
    /// The script of a dedicated worker.
    Worker,
    /// Anything else.
    Other,
}

impl Destination {
    /// Returns the destination name in lowercase.
    pub fn as_str(self) -> &'static str {
        match self {
            Destination::Document => "document",
            Destination::IFrame => "iframe",
            Destination::Style => "style",
            Destination::Image => "image",
            Destination::Font => "font",
            Destination::Script => "script",
            Destination::Video => "video",
            Destination::Audio => "audio",
            Destination::Track => "track",
            Destination::Worker => "worker",
            Destination::Other => "other",
        }
    }
}

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A request for one resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The URL to fetch. A fragment is allowed; it is not sent to servers.
    pub url: Url,
    /// The request method.
    pub method: Method,
    /// Headers to send, in addition to the default headers of the fetcher.
    /// A header here replaces a default header with the same name.
    /// `Cookie` and `Origin` are ignored: the fetcher computes them from
    /// its cookie jar and from [`Request::initiator`].
    pub headers: Headers,
    /// The request body, for `POST`, `PUT`, `PATCH` and other methods that
    /// have one.
    pub body: Option<Vec<u8>>,
    /// What the resource is for.
    pub destination: Destination,
    /// The origin of the document that started the request: the document
    /// that loads a subresource, or the document with the link or form
    /// that starts a navigation. `None` for a navigation that the user
    /// started (an address typed in the address bar, reload, back and
    /// forward).
    ///
    /// Cookies use it to decide whether the request is same-site
    /// (RFC 6265bis §5.2, see [`CookieJar`](crate::CookieJar)): a
    /// top-level navigation without an initiator counts as same-site, a
    /// subresource request without one as cross-site. A request whose
    /// method is not `GET` or `HEAD`, or whose [`Request::tainting`] is
    /// `Cors`, sends it in the `Origin` header.
    ///
    /// <https://fetch.spec.whatwg.org/#concept-request-origin>
    pub initiator: Option<Origin>,
    /// The "site for cookies" of a request that a frame document makes or
    /// that loads a frame document (RFC 6265bis §5.2.1): the origin of the
    /// top-level document if the frame (for a frame document: its parent)
    /// and all its ancestors are same-site with it, else an opaque origin.
    /// The request is same-site for cookies if this origin is same-site
    /// with the request URL. `None` for the requests of the top-level
    /// document: the site of [`Request::initiator`] decides.
    pub site_for_cookies: Option<Origin>,
    /// The request mode. [`Request::get`] and [`Request::post`] set
    /// `Navigate` for [`Destination::Document`] and
    /// [`Destination::IFrame`], and `NoCors` otherwise.
    pub mode: RequestMode,
    /// The credentials mode. The constructors set `Include`: the cookie
    /// jar decides by its `SameSite` rules.
    pub credentials: CredentialsMode,
    /// The redirect mode. The constructors set `Follow`.
    pub redirect: RedirectMode,
    /// The response tainting for the current URL. [`fetch_request`]
    /// (`crate::fetch_request`) sets it before each hop; it decides whether
    /// [`CredentialsMode::SameOrigin`] sends cookies and whether the
    /// request carries an `Origin` header.
    pub tainting: Tainting,
    /// True after a redirect from the initiator's origin to another origin
    /// and then to a third: the `Origin` header is `null`.
    ///
    /// <https://fetch.spec.whatwg.org/#concept-request-tainted-origin>
    pub tainted_origin: bool,
    /// True if a script gets the response (`fetch()`, `XMLHttpRequest`):
    /// [`fetch_request`](crate::fetch_request) then returns the filtered
    /// response of its [`ResponseKind`](crate::ResponseKind) (no headers,
    /// status and body for an opaque response; only the exposed headers for
    /// a CORS response). The constructors set false.
    pub exposed_to_script: bool,
    /// The memory that an API request holds outside the script heap
    /// ([`Reservation`]); the fetcher grows it with the response body it
    /// reads. `None` for the page's own loads.
    pub reservation: Option<Arc<Reservation>>,
    /// The "use-CORS-preflight flag": the request needs a preflight even if
    /// it is CORS-safelisted (an `XMLHttpRequest` whose `upload` has
    /// listeners). The constructors set false.
    ///
    /// <https://fetch.spec.whatwg.org/#request-use-cors-preflight-flag>
    pub use_cors_preflight: bool,
    /// True for the request of an `EventSource`: the browser, not a script, set
    /// its `Cache-Control` and `Last-Event-ID` headers, so they ask for no CORS
    /// preflight (HTML §9.2.2: the request has no "unsafe-request flag"). The
    /// constructors set false.
    pub event_stream: bool,
    /// The body of a script's `fetch()` that arrives in parts (M22 step 6,
    /// [`Incoming`]): the loader delivers the response at its head and
    /// writes the body there. `None` reads the whole body first.
    pub incoming: Option<Arc<Incoming>>,
    /// Where the `Referer` header comes from.
    pub referrer: ReferrerSource,
    /// How much of it the server gets; `None`: the policy of the client.
    pub referrer_policy: Option<ReferrerPolicy>,
    /// True if the user started the navigation: with the address bar, or with a click
    /// or a key in the document that navigates (`Sec-Fetch-User`). The constructors set
    /// false.
    pub user_activated: bool,
    /// The farthest of the URLs before the current one, after redirects
    /// (`Sec-Fetch-Site`).
    pub redirect_distance: SiteDistance,
    /// Takes the open response of a navigation if it is a file to save
    /// ([`DownloadSlot`]); the response that the loader delivers then has an
    /// empty body. Only the network fetcher does this.
    pub download: Option<Arc<DownloadSlot>>,
    /// The part of the request in a download that it shares with others
    /// ([`SharedDownload`](crate::SharedDownload)); only the loader looks at
    /// it.
    pub share: Option<Share>,
    /// How the request uses the HTTP cache.
    pub cache: CacheMode,
    /// The part of the HTTP cache that the request uses: the site of its
    /// top-level document, and for a document of another site its own site
    /// too. A request with [`Destination::Document`] needs none: it makes the
    /// top-level document. `None`: the request does not use the cache.
    pub partition: Option<Arc<str>>,
    /// The hashes that the page wants of the body. [`Loader`](crate::Loader) checks
    /// them and fails the request with [`NetError::Integrity`](crate::NetError);
    /// the fetchers do not look at them.
    pub integrity: Option<Arc<Integrity>>,
    /// What a `blob:` URL names. The owner of the Blob URL store sets it when
    /// it makes the request (the "blob URL entry" of the URL), so a script can
    /// revoke the URL afterwards. A request of a `blob:` URL without it fails.
    pub blob: Option<Arc<BlobBody>>,
    /// Where the network fetcher notes the head of the final response of a
    /// top-level navigation, before it reads the body ([`HeadSeen`]). `None`
    /// for every other request.
    pub head_seen: Option<Arc<HeadSeen>>,
    /// Work with the response that the loader does on another thread before the request
    /// completes ([`Completion::prepared`](crate::Completion)); only the loader looks at
    /// it. Not for a body that arrives in parts ([`Request::incoming`]).
    pub prepare: Option<Prepare>,
    /// Where the fetch notes the `Referer` of the last hop of the request
    /// ([`SentReferrer`]); `None` for a request that nobody asks about.
    pub sent_referrer: Option<Arc<SentReferrer>>,
}

/// The content of a `blob:` URL ([`Request::blob`]).
#[derive(Clone, PartialEq, Eq)]
pub struct BlobBody {
    /// The bytes of the blob.
    pub bytes: Arc<Vec<u8>>,
    /// The type of the blob; empty if it has none.
    pub content_type: String,
}

impl fmt::Debug for BlobBody {
    /// The bytes can be many: only their number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlobBody")
            .field("len", &self.bytes.len())
            .field("content_type", &self.content_type)
            .finish()
    }
}

fn default_mode(destination: Destination) -> RequestMode {
    if matches!(destination, Destination::Document | Destination::IFrame) {
        RequestMode::Navigate
    } else {
        RequestMode::NoCors
    }
}

impl Request {
    /// Creates a `GET` request without extra headers and without an
    /// initiator.
    pub fn get(url: Url, destination: Destination) -> Self {
        Request {
            url,
            method: Method::Get,
            headers: Headers::new(),
            body: None,
            destination,
            initiator: None,
            site_for_cookies: None,
            mode: default_mode(destination),
            credentials: CredentialsMode::Include,
            redirect: RedirectMode::Follow,
            tainting: Tainting::Basic,
            tainted_origin: false,
            exposed_to_script: false,
            reservation: None,
            use_cors_preflight: false,
            event_stream: false,
            incoming: None,
            referrer: ReferrerSource::Client,
            referrer_policy: None,
            user_activated: false,
            redirect_distance: SiteDistance::default(),
            download: None,
            share: None,
            cache: CacheMode::Default,
            partition: None,
            integrity: None,
            blob: None,
            head_seen: None,
            prepare: None,
            sent_referrer: None,
        }
    }

    /// Creates a `POST` request with `body` and a `Content-Type` header,
    /// without an initiator. The fetcher adds `Content-Length`; it adds
    /// `Origin` if [`Request::initiator`] is set.
    pub fn post(url: Url, body: Vec<u8>, content_type: &str, destination: Destination) -> Self {
        let mut headers = Headers::new();
        headers.append("Content-Type", content_type);
        Request {
            method: Method::Post,
            headers,
            body: Some(body),
            ..Request::get(url, destination)
        }
    }

    /// Sets [`Request::initiator`].
    #[must_use]
    pub fn with_initiator(mut self, initiator: Option<Origin>) -> Self {
        self.initiator = initiator;
        self
    }

    /// Fills in the client, the document or worker at `source` with the policy `policy`,
    /// where the request names no other referrer. `None`: the client has no URL to tell.
    pub fn set_client(&mut self, source: Option<Url>, policy: ReferrerPolicy) {
        if self.referrer == ReferrerSource::Client {
            self.referrer = source.map_or(ReferrerSource::Nothing, ReferrerSource::Url);
        }
        self.referrer_policy.get_or_insert(policy);
    }

    /// Before a redirect: the value that the request had at this URL is all that later
    /// hops can send, also if a response loosens the policy (Fetch "main fetch", where
    /// the referrer of the request becomes the determined one).
    pub(crate) fn fix_referrer(&mut self) {
        if matches!(self.referrer, ReferrerSource::Url(_)) {
            self.referrer = self
                .referrer_header()
                .and_then(|value| Url::parse(&value).ok())
                .map_or(ReferrerSource::Nothing, ReferrerSource::Url);
        }
    }

    /// Before a redirect: keeps how far the current URL is from the initiator.
    pub(crate) fn note_redirect(&mut self) {
        let here = SiteDistance::between(self.initiator.as_ref(), &self.url);
        self.redirect_distance = self.redirect_distance.max(here);
    }

    /// The headers that the network fetcher adds for the current URL besides the ones of the
    /// request: `Referer`, the `Sec-Fetch-*` headers and `Upgrade-Insecure-Requests`, as
    /// (lowercase name, value). A fetcher that is not the network's (a test server) uses
    /// this to see what a browser would send.
    pub fn computed_headers(&self) -> Vec<(&'static str, String)> {
        let referer = ("referer", self.referrer_header());
        std::iter::once(referer)
            .chain(crate::fetch_metadata::headers(self))
            .filter_map(|(name, value)| Some((name, value?)))
            .collect()
    }

    /// Tells [`Request::sent_referrer`] what the hop to the current URL sends.
    pub(crate) fn note_sent_referrer(&self) {
        if let Some(slot) = &self.sent_referrer {
            slot.note(self.referrer_header());
        }
    }

    /// The value of the `Referer` header for the current URL.
    pub(crate) fn referrer_header(&self) -> Option<String> {
        match &self.referrer {
            ReferrerSource::Url(source) => {
                referrer_for(source, self.referrer_policy.unwrap_or_default(), &self.url)
            }
            ReferrerSource::Client | ReferrerSource::Nothing => None,
        }
    }

    /// Sets [`Request::site_for_cookies`].
    #[must_use]
    pub fn with_site_for_cookies(mut self, site: Option<Origin>) -> Self {
        self.site_for_cookies = site;
        self
    }

    /// Returns true if the request loads a page into the top-level
    /// browsing context.
    pub fn is_top_level_navigation(&self) -> bool {
        self.destination == Destination::Document
    }

    /// Returns true if the initiator is a tuple origin that is the origin
    /// of the request URL (Fetch "same origin"). A request without an
    /// initiator, or from an opaque origin, is never same-origin.
    pub fn is_same_origin(&self) -> bool {
        self.initiator
            .as_ref()
            .is_some_and(|origin| origin.is_tuple() && *origin == self.url.origin())
    }

    /// True if the request carries credentials (cookies) and stores the
    /// cookies of the response: the credentials mode `include`, or
    /// `same-origin` while the response tainting is `Basic`.
    ///
    /// <https://fetch.spec.whatwg.org/#http-network-or-cache-fetch>
    pub fn sends_credentials(&self) -> bool {
        match self.credentials {
            CredentialsMode::Include => true,
            CredentialsMode::SameOrigin => self.tainting == Tainting::Basic,
            CredentialsMode::Omit => false,
        }
    }

    /// The value of the `Origin` header that the request carries, or
    /// `None`: Fetch's "append a request `Origin` header".
    ///
    /// - With `tainting` `Cors` the header is always there. Otherwise only a
    ///   method other than `GET` and `HEAD` sends it (the default referrer
    ///   policy `strict-origin-when-cross-origin` keeps the origin).
    /// - The value is `null` after a redirect-tainted chain, for an opaque
    ///   initiator, and for a non-CORS request from an `https:` origin to a
    ///   URL that is not `https:`.
    /// - A request without an initiator has no `Origin` header.
    ///
    /// <https://fetch.spec.whatwg.org/#append-a-request-origin-header>
    pub fn origin_header(&self) -> Option<String> {
        let origin = self.initiator.as_ref()?;
        let cors = self.tainting == Tainting::Cors;
        if !cors && self.method.is_safe() {
            return None;
        }
        let downgrade = !cors
            && matches!(origin, Origin::Tuple(scheme, _, _) if scheme == "https")
            && self.url.scheme() != "https";
        Some(if self.tainted_origin || downgrade {
            "null".to_owned()
        } else {
            origin.ascii_serialization()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_sets_method_body_and_content_type() {
        let url = Url::parse("https://a.test/login").unwrap();
        let request = Request::post(
            url.clone(),
            b"a=1".to_vec(),
            "application/x-www-form-urlencoded",
            Destination::Document,
        )
        .with_initiator(Some(url.origin()));
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.body.as_deref(), Some(&b"a=1"[..]));
        assert_eq!(
            request.headers.get("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(request.initiator, Some(url.origin()));
        assert!(request.is_top_level_navigation());
        assert!(!Method::Post.is_safe());
        assert!(Method::Get.is_safe());
        assert_eq!(request.mode, RequestMode::Navigate);
    }

    #[test]
    fn methods_are_normalized_as_fetch_does() {
        assert_eq!(Method::parse("get"), Some(Method::Get));
        assert_eq!(Method::parse("Delete"), Some(Method::Delete));
        assert_eq!(Method::parse("options"), Some(Method::Options));
        // Not normalized: `patch` stays as it is.
        assert_eq!(Method::parse("patch"), Some(Method::Other("patch".into())));
        assert_eq!(Method::parse("PATCH"), Some(Method::Patch));
        assert_eq!(Method::parse("PROPFIND").unwrap().as_str(), "PROPFIND");
        assert_eq!(Method::parse("a b"), None);
        assert_eq!(Method::parse(""), None);
        assert!(Method::is_forbidden("trace"));
        assert!(Method::is_forbidden("CONNECT"));
        assert!(!Method::is_forbidden("PUT"));
    }

    #[test]
    fn origin_header_follows_method_tainting_and_taint() {
        let url = Url::parse("https://b.test/x").unwrap();
        let a = Url::parse("https://a.test/").unwrap().origin();
        let mut request = Request::get(url, Destination::Other).with_initiator(Some(a));
        assert_eq!(request.origin_header(), None);
        request.tainting = Tainting::Cors;
        assert_eq!(request.origin_header().as_deref(), Some("https://a.test"));
        request.tainted_origin = true;
        assert_eq!(request.origin_header().as_deref(), Some("null"));
        request.tainted_origin = false;
        request.tainting = Tainting::Basic;
        request.method = Method::Put;
        assert_eq!(request.origin_header().as_deref(), Some("https://a.test"));
        // https -> http without CORS: null.
        request.url = Url::parse("http://b.test/").unwrap();
        assert_eq!(request.origin_header().as_deref(), Some("null"));
        request.initiator = None;
        assert_eq!(request.origin_header(), None);
    }
}
