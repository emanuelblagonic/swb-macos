//! [`NetworkFetcher`]: fetches from the network and from the local file
//! system.

mod cached;
mod decode;
mod file;
mod http;
mod icy;
mod lost;
#[cfg(test)]
mod test_util;
#[cfg(test)]
mod tests;

pub(crate) use http::{ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONNECT_TIMEOUT, socket_tls};
use std::sync::Arc;

use log::debug;

use crate::builtin;
use crate::cache::HttpCache;
use crate::cookies::CookieJar;
use crate::error::NetError;
use crate::fetch::{Fetcher, StreamResponse};
use crate::request::Request;
use crate::response::Response;
use crate::websocket::SocketDialer;

/// The `User-Agent` header value, also `navigator.userAgent` (ADR 0030):
/// Chrome's string in its reduced form (the major version only) for the
/// Chromium version of the reference measurements, then swb's own token,
/// as other Chromium-based browsers add theirs. Pages that test the string
/// for "Chrome" take the code path that they take in Chromium.
#[cfg(not(target_os = "macos"))]
pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/148.0.0.0 Safari/537.36 swb/",
    env!("CARGO_PKG_VERSION")
);

/// The `User-Agent` header value on macOS: Chrome's string there, which
/// names the same system on every Mac. Pages choose Command or Ctrl for their
/// shortcuts by it.
#[cfg(target_os = "macos")]
pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) ",
    "Chrome/148.0.0.0 Safari/537.36 swb/",
    env!("CARGO_PKG_VERSION")
);

/// The maximum size of a response body in bytes, after decompression.
/// Larger bodies cause [`NetError::BodyTooLarge`].
pub(crate) const MAX_BODY_SIZE: u64 = 64 * 1024 * 1024;

/// Fetches `http:`, `https:`, `file:`, `data:` and `about:` URLs.
///
/// - HTTP and HTTPS use `ureq` with `rustls`. Certificates are verified
///   against the root certificates of the operating system. The fetcher
///   does not follow redirects and returns 4xx and 5xx responses as
///   responses. Bodies are decompressed (`gzip`, `deflate`, `br`).
///   Timeouts: 15 s to connect, 60 s for the whole request. Proxies from the
///   environment (`HTTPS_PROXY`, `NO_PROXY` and so on) are used, except for
///   loopback hosts (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`),
///   which are always connected directly.
/// - `file:` URLs read the file. The `Content-Type` comes from the file
///   name extension; an unknown extension gives no `Content-Type` header.
///   A missing file gives a 404 response. A directory gives an HTML listing.
/// - `data:` URLs follow <https://fetch.spec.whatwg.org/#data-urls>.
/// - `about:blank` is an empty HTML document. Other `about:` URLs are
///   errors.
///
/// Each fetcher has its own [`CookieJar`], empty at the start, for all its
/// HTTP and HTTPS requests ([`Fetcher::cookie_jar`] returns it). A browser
/// session uses one fetcher, so that all its pages share the cookies. There
/// is no HTTP cache unless [`NetworkFetcher::with_cache`] gives it one.
#[derive(Debug)]
pub struct NetworkFetcher {
    http: http::HttpClient,
    /// See [`NetworkFetcher::with_cache`].
    cache: Option<Arc<HttpCache>>,
}

impl NetworkFetcher {
    /// Creates a fetcher with an empty cookie jar. Loads the root
    /// certificates of the operating system the first time it is called in
    /// a process.
    pub fn new() -> Self {
        NetworkFetcher {
            http: http::HttpClient::new(),
            cache: None,
        }
    }

    /// The fetcher with `cache` for its HTTP and HTTPS requests.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<HttpCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Creates a fetcher that ignores proxy settings in the environment, so
    /// that tests against a local server work everywhere.
    #[cfg(test)]
    pub(crate) fn without_proxy() -> Self {
        NetworkFetcher {
            http: http::HttpClient::without_proxy(),
            cache: None,
        }
    }

    /// [`NetworkFetcher::without_proxy`] with another time limit for a
    /// request (a stream: for its head).
    #[cfg(test)]
    pub(crate) fn without_proxy_with_timeout(request_timeout: std::time::Duration) -> Self {
        NetworkFetcher {
            http: http::HttpClient::without_proxy_with_timeout(request_timeout),
            cache: None,
        }
    }
}

impl Default for NetworkFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Fetcher for NetworkFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        debug!(
            "fetch {} {} ({})",
            request.method, request.url, request.destination
        );
        let result = match request.url.scheme() {
            "http" | "https" => match &self.cache {
                Some(cache) => cached::fetch(&self.http, cache, request),
                None => self.http.fetch(request).map(|whole| whole.response),
            },
            "file" => file::fetch(&request.url),
            _ => builtin::fetch(request).unwrap_or_else(|| {
                Err(NetError::UnsupportedScheme(
                    request.url.scheme().to_string(),
                ))
            }),
        };
        match &result {
            Ok(response) => debug!("{} {}", response.status, request.url),
            Err(error) => debug!("{} failed: {error}", request.url),
        }
        result
    }

    /// HTTP and HTTPS stream the body (no size limit); the other schemes
    /// read it whole.
    fn fetch_stream(&self, request: &Request) -> Result<StreamResponse, NetError> {
        match request.url.scheme() {
            "http" | "https" => {
                debug!(
                    "fetch (stream) {} {} ({})",
                    request.method, request.url, request.destination
                );
                match &self.cache {
                    Some(cache) => cached::fetch_stream(&self.http, cache, request),
                    None => self.http.fetch_stream(request),
                }
            }
            _ => self.fetch(request).map(StreamResponse::buffered),
        }
    }

    /// Always returns the jar: every network fetcher has one.
    fn cookie_jar(&self) -> Option<&CookieJar> {
        Some(self.http.cookie_jar())
    }

    fn socket_dialer(&self) -> Option<&SocketDialer> {
        Some(self.http.socket_dialer())
    }

    fn http_cache(&self) -> Option<&HttpCache> {
        self.cache.as_deref()
    }
}
