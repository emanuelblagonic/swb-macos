//! What a page may know about the times of a fetch (Resource Timing,
//! <https://w3c.github.io/resource-timing/>, and Fetch's "TAO check",
//! <https://fetch.spec.whatwg.org/#concept-tao-check>).
//!
//! - [`Wire`] notes what the network layer saw of one exchange (a
//!   thread-local, like the damage note of `network/lost.rs`: the worker
//!   fetches on its own thread).
//! - [`Trace`] is what [`fetch_request`](crate::fetch_following_redirects)
//!   keeps of the hops of one request.
//! - [`Timing`] is what leaves the net crate. The loader makes it, and it
//!   holds nothing of a response of another origin that did not allow it.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::cors::{self, ResponseKind};
use crate::request::{Request, RequestMode, Tainting};
use crate::response::Response;

/// Where a response came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CacheUse {
    /// The server.
    #[default]
    Network,
    /// The HTTP cache, without a question to the server.
    Local,
    /// The HTTP cache, after the server confirmed it (304).
    Validated,
}

/// What the network layer saw of one exchange.
#[derive(Clone, Debug, Default)]
pub(crate) struct Wire {
    /// `http/1.0` or `http/1.1`.
    pub(crate) protocol: Option<&'static str>,
    /// When the head of the response came.
    pub(crate) head: Option<Instant>,
    /// The bytes of the body as they came, before the content codings were
    /// undone. A streamed body adds to it while it is read.
    pub(crate) coded: Option<Arc<AtomicU64>>,
    pub(crate) cache: CacheUse,
}

thread_local! {
    static WIRE: RefCell<Wire> = RefCell::default();
}

/// Forgets what was noted before an exchange.
pub(crate) fn reset() {
    WIRE.with_borrow_mut(|wire| *wire = Wire::default());
}

/// What was noted since [`reset`].
pub(crate) fn take() -> Wire {
    WIRE.with_borrow_mut(std::mem::take)
}

/// Notes something about the exchange that runs on this thread.
pub(crate) fn note(change: impl FnOnce(&mut Wire)) {
    WIRE.with_borrow_mut(change);
}

/// What the hops of one request left.
#[derive(Clone, Debug)]
pub(crate) struct Trace {
    /// The TAO check passed for each response.
    pub(crate) allowed: bool,
    /// When the fetch of the last URL began, if a redirect led there.
    pub(crate) redirected_at: Option<Instant>,
    /// The end of the head of the last response.
    pub(crate) head: Instant,
    pub(crate) wire: Wire,
    /// The status, type and coding of the last response, if the origin of
    /// the document may know them (same-origin or CORS).
    pub(crate) body: Option<BodyInfo>,
    /// The `Content-Length` of the last response.
    content_length: Option<u64>,
    /// The URL of the last response is `https`.
    secure: bool,
}

/// The status, type and coding of a response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyInfo {
    /// The status code.
    pub status: u16,
    /// The essence of the content type, or an empty text.
    pub content_type: String,
    /// The `Content-Encoding`, or an empty text.
    pub content_encoding: String,
}

/// The details of a response: what a response of another origin keeps back
/// without `Timing-Allow-Origin`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimingDetails {
    /// From the request until the fetch of the last URL began, if a redirect
    /// led there.
    pub redirect_end: Option<Duration>,
    /// From the request until the head of the response.
    pub response_start: Duration,
    /// `http/1.1`, or an empty text for a response of the cache.
    pub protocol: &'static str,
    /// Where the response came from.
    pub cache: CacheUse,
    /// The connection is `https`.
    pub secure: bool,
    /// The bytes of the body as sent. 0 for a body that still arrives.
    pub encoded_size: u64,
    /// The bytes of the body after its content codings. 0 for a body that
    /// still arrives.
    pub decoded_size: u64,
}

/// What a page may know about the times of a request, in times from the
/// moment at which the loader got it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Until the response was there (the head of a body that arrives in
    /// parts).
    pub response_end: Duration,
    /// `None` if the response did not allow it.
    pub details: Option<TimingDetails>,
    /// `None` for an opaque response.
    pub body: Option<BodyInfo>,
}

/// Fetch's "TAO check" for one response of the chain.
fn allows_timing(request: &Request, response: &Response) -> bool {
    let origin = cors::serialized_origin(request);
    let listed = response
        .headers
        .get_all("timing-allow-origin")
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|value| value == "*" || value == origin);
    if listed {
        return true;
    }
    if request.mode == RequestMode::Navigate
        && request.initiator.is_some()
        && !request.is_same_origin()
    {
        return false;
    }
    request.tainting == Tainting::Basic
}

impl Trace {
    /// The trace of the request after one more hop of the redirect chain.
    pub(crate) fn hop(
        previous_allowed: bool,
        request: &Request,
        response: &Response,
        kind: ResponseKind,
        redirected_at: Option<Instant>,
        wire: Wire,
    ) -> Trace {
        let readable = kind == ResponseKind::Cors
            || (kind == ResponseKind::Basic
                && !request.tainted_origin
                && (request.initiator.is_none() || request.is_same_origin()));
        let body = readable.then(|| BodyInfo {
            status: response.status,
            content_type: response.content_type().map_or(String::new(), |c| c.essence),
            content_encoding: response
                .headers
                .get("content-encoding")
                .unwrap_or_default()
                .to_string(),
        });
        Trace {
            allowed: previous_allowed && allows_timing(request, response),
            redirected_at,
            head: wire.head.unwrap_or_else(Instant::now),
            body,
            content_length: response
                .headers
                .get("content-length")
                .and_then(|value| value.trim().parse().ok()),
            secure: request.url.scheme() == "https",
            wire,
        }
    }

    /// The bytes as sent of a body of `decoded` bytes: counted on the way,
    /// else the `Content-Length` (a stored response), else the decoded ones.
    pub(crate) fn coded_size(&self, decoded: u64) -> u64 {
        let counted = self.wire.coded.as_ref().map(|c| c.load(Ordering::Relaxed));
        counted
            .filter(|&n| n > 0)
            .or(self.content_length)
            .unwrap_or(decoded)
    }

    /// What the page may know, for a request that began at `begun`. `decoded`
    /// is the length of the body, or `None` for one that still arrives.
    pub(crate) fn timing(&self, begun: Instant, decoded: Option<u64>) -> Timing {
        let since = |at: Instant| at.saturating_duration_since(begun);
        let details = self.allowed.then(|| TimingDetails {
            redirect_end: self.redirected_at.map(since),
            response_start: since(self.head),
            protocol: match self.wire.cache {
                CacheUse::Local => "",
                _ => self.wire.protocol.unwrap_or("http/1.1"),
            },
            cache: self.wire.cache,
            secure: self.secure,
            encoded_size: decoded.map_or(0, |n| self.coded_size(n)),
            decoded_size: decoded.unwrap_or(0),
        });
        Timing {
            response_end: since(Instant::now()),
            details,
            body: self.body.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::Destination;
    use url::Url;

    fn request(url: &str) -> Request {
        let mut request = Request::get(Url::parse(url).unwrap(), Destination::Image);
        request.initiator = Some(Url::parse("https://page.test/").unwrap().origin());
        request
    }

    fn response(tao: &[&str]) -> Response {
        Response {
            url: Url::parse("https://other.test/a").unwrap(),
            status: 200,
            headers: tao.iter().map(|v| ("timing-allow-origin", *v)).collect(),
            body: Vec::new(),
            redirected: false,
        }
    }

    #[test]
    fn the_tao_check() {
        let same = request("https://page.test/a");
        assert!(allows_timing(&same, &response(&[])));
        let mut other = request("https://other.test/a");
        other.tainting = Tainting::Opaque;
        assert!(!allows_timing(&other, &response(&[])));
        assert!(!allows_timing(
            &other,
            &response(&["https://page.test:444"])
        ));
        assert!(!allows_timing(&other, &response(&["null"])));
        for tao in [
            "*",
            "https://page.test",
            "https://a.test, https://page.test",
        ] {
            assert!(allows_timing(&other, &response(&[tao])), "{tao}");
        }
        other.tainted_origin = true;
        assert!(!allows_timing(&other, &response(&["https://page.test"])));
        assert!(allows_timing(&other, &response(&["null"])));
    }
}
