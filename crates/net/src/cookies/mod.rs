//! Cookies: the [`CookieJar`] of a browser session.
//!
//! The jar follows RFC 6265bis
//! (<https://datatracker.ietf.org/doc/draft-ietf-httpbis-rfc6265bis/>):
//!
//! - `parse.rs`: the `Set-Cookie` header (§5.6); `date.rs`: cookie dates
//!   (§5.1.1).
//! - `store.rs`: the storage model (§5.7), retrieval of the `Cookie`
//!   header (§5.8), expiry, and Chromium's limits.
//! - This file: the jar and the same-site context of a request (§5.2).
//!
//! Where the draft leaves a choice to the user agent, swb does what
//! Chromium does:
//!
//! - A cookie without `SameSite` is treated as `Lax` ("Lax by default").
//! - Sites are schemeful: `http://a.com` and `https://a.com` are different
//!   sites.
//! - `http:` URLs to `localhost` and to loopback IP addresses count as
//!   secure (they can set and get `Secure` cookies). Unlike Chromium, swb
//!   does not count `*.localhost` (see `site::is_secure`).
//! - Cookies live at most 400 days; a name and value have at most 4096
//!   bytes together; an attribute value has at most 1024 bytes.
//! - At most 180 cookies per registrable domain (then the least recently
//!   used ones are evicted down to 150) and 3300 in total (down to 3000).
//! - Third-party cookies (`SameSite=None; Secure`) are allowed.
//!
//! The non-HTTP API (`document.cookie`): [`CookieJar::set_script_cookie`]
//! and [`CookieJar::script_cookie_string`] use the same rules as a response
//! and a request of the document itself, except that a script cannot set
//! an `HttpOnly` cookie, cannot replace or delete one, and does not see
//! one (§5.7 steps 12 and 23, §5.8 step 2). A tab inside a name or a value
//! rejects a script's cookie (measured in Chromium).
//!
//! A new cookie that replaces another with a different value gets a new
//! creation time (the draft keeps the old one; with the same value swb
//! keeps it too), and `Partitioned` without `Secure` is rejected. Both are
//! measured in Chromium with scripts and applied to `Set-Cookie` too (one
//! store for both APIs).
//!
//! Not supported: partitioning (a `Partitioned` cookie is stored
//! unpartitioned), cookie priorities, Chromium's "Lax+POST"
//! exception for new cookies without `SameSite`. The jar lives in memory;
//! the browser window on macOS saves its cookies ([`CookieJar::revision`]) and
//! gives them back at the next start ([`CookieJar::restore`], ADR 0064).

mod date;
mod parse;
mod store;

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, debug, log};
use url::{Origin, Url};

use crate::headers::Headers;
use crate::request::Request;
use crate::site::same_site_as_url;
pub(crate) use date::parse as parse_date;
use store::{Access, Store};

/// The `SameSite` attribute of a cookie.
///
/// <https://datatracker.ietf.org/doc/html/draft-ietf-httpbis-rfc6265bis#section-5.6.7>
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SameSite {
    /// Sent only with same-site requests.
    Strict,
    /// Also sent with cross-site top-level navigations that use `GET`.
    Lax,
    /// Sent with all requests. Requires `Secure`.
    None,
    /// No attribute, or an unknown value. Treated as [`SameSite::Lax`].
    Default,
}

impl SameSite {
    /// Returns the name of the value: `Strict`, `Lax`, `None` or `Default`.
    pub fn as_str(self) -> &'static str {
        match self {
            SameSite::Strict => "Strict",
            SameSite::Lax => "Lax",
            SameSite::None => "None",
            SameSite::Default => "Default",
        }
    }
}

/// A cookie in a [`CookieJar`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    /// The name. It can be empty.
    pub name: String,
    /// The value.
    pub value: String,
    /// The host that set the cookie (host-only cookies) or the value of
    /// the `Domain` attribute, without a leading dot.
    pub domain: String,
    /// True if the cookie is sent only to [`Cookie::domain`] itself, not to
    /// its subdomains (it had no `Domain` attribute).
    pub host_only: bool,
    /// The path.
    pub path: String,
    /// Sent only over secure connections.
    pub secure: bool,
    /// Hidden from scripts.
    pub http_only: bool,
    /// The `SameSite` attribute.
    pub same_site: SameSite,
    /// The expiry time in seconds since the Unix epoch, or `None` for a
    /// session cookie.
    pub expires: Option<i64>,
}

/// How a request relates to the site of the document that started it.
///
/// The "site for cookies" of a request of the top-level document is the
/// site of its initiator, and that of a top-level navigation is the site of
/// the request URL. A request of a frame document, or one that loads a
/// frame document, carries its site for cookies
/// ([`Request::site_for_cookies`]): the top-level origin while the frames
/// on the way are same-site with it, else an opaque origin, which is
/// same-site with nothing (ADR 0031 section 3). This gives Chromium's three
/// contexts:
///
/// <https://datatracker.ietf.org/doc/html/draft-ietf-httpbis-rfc6265bis#section-5.2>
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SameSiteContext {
    /// The initiator is same-site with the request URL, or the request is a
    /// top-level navigation without an initiator (the user started it).
    /// All cookies apply.
    SameSite,
    /// A top-level navigation started by a cross-site document. Retrieval
    /// sends `Lax` cookies only for `GET`; any cookie can be set.
    CrossSiteNavigation,
    /// A subresource request to another site, or a subresource request
    /// without an initiator. Only `SameSite=None` cookies are sent and
    /// set.
    CrossSite,
}

impl SameSiteContext {
    /// Returns the context of `request`, from the sites of its initiator
    /// and its URL, and from its destination.
    pub(crate) fn of(request: &Request) -> Self {
        let same_site = match (&request.site_for_cookies, &request.initiator) {
            (Some(site), _) => same_site_as_url(site, &request.url),
            (None, initiator) => Self::initiator_same_site(request, initiator.as_ref()),
        };
        if same_site {
            SameSiteContext::SameSite
        } else if request.is_top_level_navigation() {
            SameSiteContext::CrossSiteNavigation
        } else {
            SameSiteContext::CrossSite
        }
    }

    /// True if the initiator of a request of the top-level document is
    /// same-site with the request URL.
    fn initiator_same_site(request: &Request, initiator: Option<&Origin>) -> bool {
        match initiator {
            // Only the user starts requests without an initiator, and the
            // user starts only navigations. A subresource request without
            // one is a bug in the caller; it gets the fewest cookies.
            None => request.is_top_level_navigation(),
            Some(initiator) => same_site_as_url(initiator, &request.url),
        }
    }
}

/// The cookie store of one browser session, in memory.
///
/// [`NetworkFetcher`](crate::NetworkFetcher) has one jar. It adds the
/// `Cookie` header to each HTTP request and stores the `Set-Cookie` headers
/// of each response, including redirect responses. Only `http:` and
/// `https:` URLs have cookies. The jar can be used from several threads.
#[derive(Default)]
pub struct CookieJar {
    store: Mutex<Store>,
    /// The source of the current time; `None`: the system time.
    time: Mutex<Option<TimeSource>>,
}

/// A source of the current time for a [`CookieJar`]: seconds since the Unix
/// epoch. A page with a fixed or virtual clock gives its jar the page clock
/// ([`CookieJar::set_time_source`]), so that a cookie whose expiry a script
/// computed from `Date.now()` expires at the page's time, not the system's.
pub type TimeSource = Arc<dyn Fn() -> i64 + Send + Sync>;

impl CookieJar {
    /// Creates an empty jar.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the source of the current time for the expiry of cookies, on
    /// both paths (`Set-Cookie` and `Cookie` headers, `document.cookie`).
    /// `None` returns to the system time.
    pub fn set_time_source(&self, source: Option<TimeSource>) {
        *self.time.lock().unwrap_or_else(PoisonError::into_inner) = source;
    }

    /// The current time in seconds since the Unix epoch: the time source's,
    /// or the system time.
    fn now(&self) -> i64 {
        let source = self
            .time
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        source.map_or_else(unix_now, |now| now())
    }

    /// Returns the value of the `Cookie` header for `request`, or `None` if
    /// no cookie applies.
    pub fn cookie_header(&self, request: &Request) -> Option<String> {
        self.cookie_header_at(request, self.now())
    }

    /// Stores the cookies of the `Set-Cookie` headers in `headers`, the
    /// response headers for `request`. Invalid cookies are ignored with a
    /// warning; cookies that the request may not set (for example a
    /// cross-site subresource) are ignored with a debug message.
    pub fn store_response_cookies(&self, request: &Request, headers: &Headers) {
        self.store_response_cookies_at(request, headers, self.now());
    }

    /// Returns the cookies that a script at `url` sees (the getter of
    /// `document.cookie`, the "non-HTTP API" of §5.8): the value of a
    /// `Cookie` header without the `HttpOnly` cookies, for a request from
    /// the document itself (same-site). An empty string if none applies or
    /// if `url` is not an `http:` or `https:` URL.
    pub fn script_cookie_string(&self, url: &Url) -> String {
        self.script_cookie_string_at(url, self.now())
    }

    /// Stores the cookie of `line`, a string that a script wrote to
    /// `document.cookie` at `url` (the "non-HTTP API" of §5.7). It follows
    /// the rules of a response from `url` to its own document, and a script
    /// cannot set `HttpOnly` or replace or delete an `HttpOnly` cookie. A
    /// rejected cookie is ignored with a debug message.
    pub fn set_script_cookie(&self, url: &Url, line: &str) {
        self.set_script_cookie_at(url, line, self.now());
    }

    /// [`CookieJar::script_cookie_string`] for a document of a frame: `site_for_cookies`
    /// is the site that the frame's requests have ([`Request::site_for_cookies`]). A
    /// frame whose site for cookies is not same-site with `url` sees only
    /// `SameSite=None` cookies (ADR 0031 section 3).
    pub fn script_cookie_string_in(&self, url: &Url, site_for_cookies: &Origin) -> String {
        if !has_cookies(url) {
            return String::new();
        }
        let access = script_access_in(url, site_for_cookies, self.now());
        self.lock().header(&access).unwrap_or_default()
    }

    /// [`CookieJar::set_script_cookie`] for a document of a frame, as
    /// [`CookieJar::script_cookie_string_in`]: a cross-site frame sets only
    /// `SameSite=None` cookies.
    pub fn set_script_cookie_in(&self, url: &Url, line: &str, site_for_cookies: &Origin) {
        if !has_cookies(url) {
            return;
        }
        let access = script_access_in(url, site_for_cookies, self.now());
        if let Err(reason) = self.lock().set(line, &access) {
            debug!("{url}: script cookie {} rejected: {reason}", log_name(line));
        }
    }

    /// Returns all cookies that have not expired, oldest first.
    pub fn cookies(&self) -> Vec<Cookie> {
        self.lock().all(self.now())
    }

    /// Removes all cookies.
    pub fn clear(&self) {
        self.lock().clear();
    }

    /// A number that grows with every change of the cookies.
    pub fn revision(&self) -> u64 {
        self.lock().revision()
    }

    /// Puts cookies of an earlier session back, oldest first
    /// ([`CookieJar::cookies`]). Expired ones are left out.
    pub fn restore(&self, cookies: impl IntoIterator<Item = Cookie>) {
        let now = self.now();
        let mut store = self.lock();
        for cookie in cookies {
            store.restore(cookie, now);
        }
    }

    pub(crate) fn cookie_header_at(&self, request: &Request, now: i64) -> Option<String> {
        if !has_cookies(&request.url) {
            return None;
        }
        self.lock().header(&access(request, now))
    }

    pub(crate) fn store_response_cookies_at(&self, request: &Request, headers: &Headers, now: i64) {
        if !has_cookies(&request.url) {
            return;
        }
        let access = access(request, now);
        let mut store = self.lock();
        for line in headers.get_all("set-cookie") {
            if let Err(reason) = store.set(line, &access) {
                let level = if reason.is_malformed() {
                    Level::Warn
                } else {
                    Level::Debug
                };
                let name = log_name(line);
                log!(level, "{}: cookie {name} rejected: {reason}", request.url);
            }
        }
    }

    pub(crate) fn script_cookie_string_at(&self, url: &Url, now: i64) -> String {
        if !has_cookies(url) {
            return String::new();
        }
        self.lock()
            .header(&script_access(url, now))
            .unwrap_or_default()
    }

    pub(crate) fn set_script_cookie_at(&self, url: &Url, line: &str, now: i64) {
        if !has_cookies(url) {
            return;
        }
        if let Err(reason) = self.lock().set(line, &script_access(url, now)) {
            debug!("{url}: script cookie {} rejected: {reason}", log_name(line));
        }
    }

    fn lock(&self) -> MutexGuard<'_, Store> {
        // The store has no invariants that a panic could break halfway.
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for CookieJar {
    /// Shows the number of cookies, not their values. Does not wait for
    /// the lock.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("CookieJar");
        if let Ok(store) = self.store.try_lock() {
            debug.field("cookies", &store.len(self.now()));
        }
        debug.finish_non_exhaustive()
    }
}

fn access(request: &Request, now: i64) -> Access<'_> {
    Access {
        url: &request.url,
        context: SameSiteContext::of(request),
        safe_method: request.method.is_safe(),
        now,
        non_http: false,
    }
}

/// The access of a script of the document at `url`: same-site, `GET`.
fn script_access(url: &Url, now: i64) -> Access<'_> {
    Access {
        url,
        context: SameSiteContext::SameSite,
        safe_method: true,
        now,
        non_http: true,
    }
}

/// The access of a script of a frame document at `url`: same-site if the frame's site for
/// cookies is, else cross-site (the same rule as for the frame's requests).
fn script_access_in<'a>(url: &'a Url, site_for_cookies: &Origin, now: i64) -> Access<'a> {
    Access {
        context: if same_site_as_url(site_for_cookies, url) {
            SameSiteContext::SameSite
        } else {
            SameSiteContext::CrossSite
        },
        ..script_access(url, now)
    }
}

/// Returns the cookie name of a `Set-Cookie` value for log messages. A
/// nameless cookie gives `<nameless>`: its value can be a session token.
fn log_name(line: &str) -> String {
    let name_value = line.split(';').next().unwrap_or_default();
    match name_value.split_once('=') {
        Some((name, _)) if !name.trim().is_empty() => format!("{:?}", name.trim()),
        _ => "<nameless>".to_owned(),
    }
}

/// Only HTTP and HTTPS responses set cookies and only HTTP and HTTPS
/// requests send them.
fn has_cookies(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Returns the current time in seconds since the Unix epoch.
fn unix_now() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(error) => i64::try_from(error.duration().as_secs()).map_or(i64::MIN, |s| -s),
    }
}

#[cfg(test)]
mod tests;
