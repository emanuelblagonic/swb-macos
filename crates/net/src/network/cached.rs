//! Requests through the HTTP cache: Fetch's "HTTP-network-or-cache fetch"
//! with the cache modes, the validation and the invalidation.
//!
//! <https://fetch.spec.whatwg.org/#http-network-or-cache-fetch>
//!
//! Measured in Chromium and followed here: a request with `If-None-Match` or
//! another condition of its own goes to the server and its 304 to the caller;
//! one with `Cache-Control: no-cache`, `max-age=0` or `Pragma: no-cache` goes
//! to the server, and its response is stored; a fresh `GET` response answers a
//! `HEAD`, and the response to a `HEAD` is not stored; an unsafe method
//! removes the stored response if its own response is not an error.

use std::io::{self, Read};
use std::sync::Arc;

use log::debug;

use super::http::HttpClient;
use crate::cache::{CacheKey, HttpCache, Stored, identifies_user, policy};
use crate::error::NetError;
use crate::fetch::StreamResponse;
use crate::headers::Headers;
use crate::request::{CacheMode, Destination, Method, Request};
use crate::response::Response;
use crate::timing::{self, CacheUse};

/// The headers with which a request sets its own condition.
/// <https://fetch.spec.whatwg.org/#http-network-or-cache-fetch>, step 8.17.
const CONDITIONS: [&str; 5] = [
    "if-modified-since",
    "if-none-match",
    "if-unmodified-since",
    "if-match",
    "if-range",
];

/// What the cache says about a request.
enum Plan {
    /// The cache has no part in it.
    Around,
    /// It changes the resource of the key.
    Unsafe(CacheKey),
    /// The answer.
    Hit(Arc<Stored>),
    /// The server is to answer.
    Ask(Box<Ask>),
}

/// A request to the server whose response the cache may store.
struct Ask {
    request: Request,
    /// The headers that it sends, for `Vary`.
    sent: Headers,
    /// The place of the response; `None` if it is not to be stored.
    key: Option<CacheKey>,
    /// The stored response that a 304 confirms.
    stale: Option<Arc<Stored>>,
    time: u64,
    /// [`HttpCache::clears`] when the request began.
    clears: u64,
}

/// [`HttpClient::fetch`] through `cache`.
pub(super) fn fetch(
    http: &HttpClient,
    cache: &HttpCache,
    request: &Request,
) -> Result<Response, NetError> {
    match plan(http, cache, request)? {
        Plan::Around => http.fetch(request).map(|whole| whole.response),
        Plan::Unsafe(key) => {
            let response = http.fetch(request)?.response;
            invalidate(cache, &key, response.status);
            Ok(response)
        }
        Plan::Hit(stored) => {
            note_cache(CacheUse::Local);
            Ok(deliver(&stored, request))
        }
        Plan::Ask(ask) => {
            let whole = http.fetch(&ask.request)?;
            let response = whole.response;
            if let Some(stored) = ask.confirmed(cache, &response) {
                note_cache(CacheUse::Validated);
                return Ok(deliver(&stored, request));
            }
            let taken = request
                .download
                .as_ref()
                .is_some_and(|slot| slot.takes(&response));
            if whole.complete && !taken {
                ask.store(cache, &response, || response.body.clone());
            } else {
                ask.forget(cache);
            }
            Ok(response)
        }
    }
}

/// [`HttpClient::fetch_stream`] through `cache`: the body is stored when its
/// reader has read it to the end.
pub(super) fn fetch_stream(
    http: &HttpClient,
    cache: &Arc<HttpCache>,
    request: &Request,
) -> Result<StreamResponse, NetError> {
    match plan(http, cache, request)? {
        Plan::Around => http.fetch_stream(request),
        Plan::Unsafe(key) => {
            let response = http.fetch_stream(request)?;
            invalidate(cache, &key, response.head.status);
            Ok(response)
        }
        Plan::Hit(stored) => {
            note_cache(CacheUse::Local);
            Ok(StreamResponse::buffered(stored.response(request)))
        }
        Plan::Ask(ask) => {
            let StreamResponse { head, body } = http.fetch_stream(&ask.request)?;
            if let Some(stored) = ask.confirmed(cache, &head) {
                note_cache(CacheUse::Validated);
                return Ok(StreamResponse::buffered(stored.response(request)));
            }
            ask.forget(cache);
            if ask.key.is_none() || !policy::may_store(head.status, &head.headers) {
                return Ok(StreamResponse { head, body });
            }
            let copy = Copy {
                body,
                read: Vec::new(),
                target: Some((ask, head.clone(), Arc::clone(cache))),
            };
            Ok(StreamResponse {
                head,
                body: Box::new(copy),
            })
        }
    }
}

fn note_cache(used: CacheUse) {
    timing::note(|wire| wire.cache = used);
}

/// The stored response, or its head if a download takes the body.
fn deliver(stored: &Stored, request: &Request) -> Response {
    let mut response = stored.response(request);
    if let Some(slot) = &request.download
        && slot.takes(&response)
    {
        slot.put(StreamResponse::buffered(response.clone()));
        response.body = Vec::new();
    }
    response
}

fn invalidate(cache: &HttpCache, key: &CacheKey, status: u16) {
    if (200..400).contains(&status) {
        cache.invalidate(key);
    }
}

fn plan(http: &HttpClient, cache: &HttpCache, request: &Request) -> Result<Plan, NetError> {
    let Some(key) = CacheKey::of(request) else {
        return only_if_cached(request, Plan::Around);
    };
    let head = request.method == Method::Head;
    if !head && request.method != Method::Get {
        return Ok(match request.method {
            Method::Options => Plan::Around,
            _ => Plan::Unsafe(key),
        });
    }
    if request.body.is_some()
        || request.event_stream
        || request.headers.contains("range")
        || matches!(request.destination, Destination::Video | Destination::Audio)
    {
        return only_if_cached(request, Plan::Around);
    }
    let mode = mode_of(request);
    let mut ask = Ask {
        request: request.clone(),
        sent: http.headers_of(request),
        key: Some(key.clone()),
        stale: None,
        time: cache.now(),
        clears: cache.clears(),
    };
    match mode {
        Mode::Own => {
            ask.key = None;
            ask.add_header("cache-control", "max-age=0");
            return Ok(Plan::Ask(Box::new(ask)));
        }
        Mode::Cache(CacheMode::NoStore) => {
            ask.key = None;
            ask.go_around();
            return Ok(Plan::Ask(Box::new(ask)));
        }
        Mode::Cache(CacheMode::Reload) => {
            ask.key = ask.key.filter(|_| !head);
            ask.go_around();
            return Ok(Plan::Ask(Box::new(ask)));
        }
        Mode::Cache(_) => {}
    }
    let stored = cache.find(&key, &ask.sent);
    let usable = stored.as_ref().is_some_and(|stored| match request.cache {
        CacheMode::ForceCache | CacheMode::OnlyIfCached => true,
        CacheMode::NoCache => false,
        _ => stored.is_fresh(ask.time),
    });
    if usable && let Some(stored) = stored {
        debug!("cache hit {}", request.url);
        if head {
            let empty = Stored {
                body: Arc::default(),
                ..stored.as_ref().clone()
            };
            return Ok(Plan::Hit(Arc::new(empty)));
        }
        return Ok(Plan::Hit(stored));
    }
    if head {
        ask.key = None;
        return only_if_cached(request, Plan::Ask(Box::new(ask)));
    }
    if request.cache == CacheMode::NoCache {
        ask.add_header("cache-control", "max-age=0");
    }
    if let Some(stored) = stored {
        ask.validate(&stored);
    }
    only_if_cached(request, Plan::Ask(Box::new(ask)))
}

/// `plan`, which asks the server, unless the request does not allow that.
fn only_if_cached(request: &Request, plan: Plan) -> Result<Plan, NetError> {
    if request.cache == CacheMode::OnlyIfCached {
        return Err(NetError::Blocked(format!(
            "{} is not in the cache",
            request.url
        )));
    }
    Ok(plan)
}

/// How a request uses the cache.
enum Mode {
    /// It has a condition of its own.
    Own,
    Cache(CacheMode),
}

fn mode_of(request: &Request) -> Mode {
    if request.cache != CacheMode::Default {
        return Mode::Cache(request.cache);
    }
    if CONDITIONS.iter().any(|name| request.headers.contains(name)) {
        return Mode::Own;
    }
    let control = policy::CacheControl::of(&request.headers);
    if control.no_store {
        return Mode::Cache(CacheMode::NoStore);
    }
    if control.no_cache || control.max_age == Some(0) {
        return Mode::Cache(CacheMode::Reload);
    }
    Mode::Cache(CacheMode::Default)
}

impl Ask {
    fn add_header(&mut self, name: &str, value: &str) {
        if !self.request.headers.contains(name) {
            self.request.headers.append(name, value);
        }
    }

    /// Tells the caches on the way to ask the server.
    fn go_around(&mut self) {
        if !self.request.headers.contains("cache-control") {
            self.add_header("pragma", "no-cache");
            self.add_header("cache-control", "no-cache");
        }
    }

    /// Asks whether `stored` is still valid.
    fn validate(&mut self, stored: &Arc<Stored>) {
        for (field, condition) in [
            ("etag", "if-none-match"),
            ("last-modified", "if-modified-since"),
        ] {
            if let Some(value) = stored.headers.get(field) {
                self.request.headers.append(condition, value);
                self.stale = Some(Arc::clone(stored));
            }
        }
    }

    /// The stored response, if `response` is the 304 that confirms it: with
    /// the new headers, and stored again.
    fn confirmed(&self, cache: &HttpCache, response: &Response) -> Option<Arc<Stored>> {
        let stale = self.stale.as_ref().filter(|_| response.status == 304)?;
        debug!("cache entry confirmed {}", self.request.url);
        let mut stored = Stored::clone(stale);
        policy::update(&mut stored.headers, &response.headers);
        stored.request_time = self.time;
        stored.response_time = cache.now();
        stored.vary = policy::vary_hash(&stored.headers, &self.sent);
        let personal = self.is_personal(&response.headers);
        stored.personal |= personal;
        let stored = Arc::new(stored);
        if let Some(key) = &self.key {
            if policy::may_store(stored.status, &stored.headers) {
                cache.store(key, Arc::clone(&stored), self.clears);
            } else {
                cache.remove(key);
            }
        }
        Some(stored)
    }

    fn is_personal(&self, response: &Headers) -> bool {
        identifies_user(&self.sent) || response.contains("set-cookie")
    }

    /// Stores `response` with `body`, or forgets the old one.
    fn store(&self, cache: &HttpCache, response: &Response, body: impl FnOnce() -> Vec<u8>) {
        let Some(key) = &self.key else {
            return;
        };
        if !policy::may_store(response.status, &response.headers) {
            self.forget(cache);
            return;
        }
        let stored = Stored {
            url: key.url().clone(),
            status: response.status,
            headers: policy::stored_headers(&response.headers),
            body: Arc::new(body()),
            request_time: self.time,
            response_time: cache.now(),
            vary: policy::vary_hash(&response.headers, &self.sent),
            personal: self.is_personal(&response.headers),
        };
        cache.store(key, Arc::new(stored), self.clears);
    }

    /// Another response than the stored one came.
    fn forget(&self, cache: &HttpCache) {
        if let Some(key) = &self.key {
            cache.remove(key);
        }
    }
}

/// The body of a streamed response, which goes to the cache at its end.
struct Copy {
    body: Box<dyn Read + Send>,
    read: Vec<u8>,
    /// `None` when the body cannot go there (any more).
    target: Option<(Box<Ask>, Response, Arc<HttpCache>)>,
}

impl Read for Copy {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let result = self.body.read(buf);
        match &result {
            Ok(0) => {
                if let Some((ask, head, cache)) = self.target.take() {
                    ask.store(&cache, &head, || std::mem::take(&mut self.read));
                }
            }
            Ok(n) => {
                if let Some((_, _, cache)) = &self.target {
                    self.read
                        .extend_from_slice(buf.get(..*n).unwrap_or_default());
                    if self.read.len() > cache.largest_body() {
                        self.target = None;
                        self.read = Vec::new();
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => {
                self.target = None;
                self.read = Vec::new();
            }
        }
        result
    }
}

#[cfg(test)]
mod tests;
