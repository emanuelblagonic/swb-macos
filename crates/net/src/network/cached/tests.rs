//! Tests of the cached fetch against a local server. The expected numbers of
//! requests and their headers are Chromium 159's, measured with the same
//! responses (ADR 0172).

use std::io::Write as _;
use std::net::{SocketAddr, TcpListener};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use url::{Origin, Url};

use super::*;
use crate::cache::Limits;
use crate::fetch::Fetcher;
use crate::network::NetworkFetcher;
use crate::request::{CredentialsMode, RequestMode};
use crate::{DownloadSlot, is_attachment};

/// What the server answers: from the request head to a whole response.
type Answer = Box<dyn Fn(&str) -> String + Send + Sync>;

struct Site {
    address: SocketAddr,
    /// The heads of the requests, in lower case.
    seen: Arc<Mutex<Vec<String>>>,
    fetcher: NetworkFetcher,
    cache: Arc<HttpCache>,
    /// Seconds since the start.
    clock: Arc<AtomicI64>,
}

/// 2026-01-01 00:00:00 UTC.
const START: i64 = 1_767_225_600;

fn site(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Site {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&seen);
    let answer: Answer = Box::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n > 0) {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).to_lowercase();
            log.lock().unwrap().push(head.clone());
            let _ = stream.write_all(answer(&head).as_bytes());
        }
    });
    let clock = Arc::new(AtomicI64::new(0));
    let time = Arc::clone(&clock);
    let cache = Arc::new(
        HttpCache::new(Limits::default())
            .with_time_source(Arc::new(move || START + time.load(Ordering::SeqCst))),
    );
    Site {
        address,
        seen,
        fetcher: NetworkFetcher::without_proxy().with_cache(Arc::clone(&cache)),
        cache,
        clock,
    }
}

fn respond(status: &str, headers: &str, body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n{headers}\r\n{body}"
    )
}

/// A site that answers everything with status 200 and `headers`, and with a
/// 304 (that has `Set-Cookie`) if the request has the tag `"t"`.
fn plain(headers: &'static str) -> Site {
    site(move |head| {
        if head.contains("if-none-match: \"t\"") {
            return respond("304 Not Modified", "X-New: 1\r\nSet-Cookie: v=1\r\n", "");
        }
        respond("200 OK", headers, "body")
    })
}

impl Site {
    fn request(&self, path: &str) -> Request {
        let url = Url::parse(&format!("http://{}{path}", self.address)).unwrap();
        let mut request = Request::get(url, Destination::Other).with_initiator(Some(self.origin()));
        request.mode = RequestMode::Cors;
        request.partition = Some("http://top.test".into());
        request
    }

    fn origin(&self) -> Origin {
        Url::parse(&format!("http://{}/", self.address))
            .unwrap()
            .origin()
    }

    fn with(&self, change: impl FnOnce(&mut Request)) -> Result<Response, NetError> {
        let mut request = self.request("/x");
        change(&mut request);
        self.fetcher.fetch(&request)
    }

    fn mode(&self, cache: CacheMode) -> Result<Response, NetError> {
        self.with(|request| request.cache = cache)
    }

    fn get(&self) -> Response {
        self.with(|_| {}).unwrap()
    }

    /// The number of requests since the last call.
    fn count(&self) -> usize {
        self.heads().len()
    }

    fn heads(&self) -> Vec<String> {
        std::mem::take(&mut self.seen.lock().unwrap())
    }

    fn wait(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }
}

#[test]
fn a_fresh_response_answers_until_it_is_stale() {
    let site = plain("Cache-Control: max-age=100\r\nETag: \"t\"\r\nX-Old: 1\r\n");
    assert_eq!(site.get().body, b"body");
    let hit = site.get();
    assert_eq!((hit.status, hit.body.as_slice()), (200, b"body".as_slice()));
    assert_eq!(hit.headers.get("x-old"), Some("1"));
    assert_eq!(site.count(), 1);
    site.wait(100);
    // A 304 brings new headers and a new time.
    let confirmed = site.get();
    assert_eq!(
        (confirmed.status, confirmed.body.as_slice()),
        (200, b"body".as_slice())
    );
    assert_eq!(confirmed.headers.get("x-new"), Some("1"));
    assert_eq!(confirmed.headers.get("x-old"), Some("1"));
    let heads = site.heads();
    assert_eq!(heads.len(), 1);
    assert!(heads[0].contains("if-none-match: \"t\"") && !heads[0].contains("cache-control"));
    site.get();
    assert_eq!(site.count(), 0);
}

#[test]
fn the_cache_modes() {
    let site = plain("Cache-Control: max-age=100\r\nETag: \"t\"\r\n");
    assert!(site.mode(CacheMode::OnlyIfCached).is_err());
    assert_eq!(site.count(), 0);
    // `no-store` neither reads nor writes.
    site.mode(CacheMode::NoStore).unwrap();
    assert!(site.heads()[0].contains("cache-control: no-cache\r\n"));
    site.get();
    assert_eq!(site.count(), 1);
    site.mode(CacheMode::NoStore).unwrap();
    assert_eq!(site.count(), 1);
    // `reload` asks without a condition, `no-cache` with one.
    site.mode(CacheMode::Reload).unwrap();
    let head = site.heads().remove(0);
    assert!(head.contains("pragma: no-cache") && head.contains("cache-control: no-cache"));
    assert!(!head.contains("if-none-match"));
    assert_eq!(site.mode(CacheMode::NoCache).unwrap().status, 200);
    let head = site.heads().remove(0);
    assert!(head.contains("cache-control: max-age=0") && head.contains("if-none-match: \"t\""));
    // The others take a stale response too.
    site.wait(1000);
    site.mode(CacheMode::ForceCache).unwrap();
    site.mode(CacheMode::OnlyIfCached).unwrap();
    assert_eq!(site.count(), 0);
}

/// A response without validators and lifetime is stored, but answers only
/// `force-cache`.
#[test]
fn a_response_that_says_nothing_is_not_fresh() {
    let site = plain("");
    site.get();
    site.get();
    assert_eq!(site.count(), 2);
    site.mode(CacheMode::ForceCache).unwrap();
    assert_eq!(site.count(), 0);
    let site = plain("Cache-Control: no-store\r\n");
    site.get();
    site.mode(CacheMode::ForceCache).unwrap();
    assert_eq!((site.count(), site.cache.memory_use().0), (2, 0));
}

#[test]
fn the_headers_of_the_caller_count() {
    let site = plain("Cache-Control: max-age=100\r\nETag: \"t\"\r\n");
    site.get();
    site.count();
    let send = |name: &str, value: &str| {
        let response = site.with(|r| r.headers.append(name, value)).unwrap();
        (site.count(), response.status)
    };
    // Its own condition: the 304 is its answer.
    assert_eq!(send("If-None-Match", "\"t\""), (1, 304));
    assert_eq!(send("If-None-Match", "\"z\""), (1, 200));
    assert_eq!(send("Cache-Control", "no-cache"), (1, 200));
    assert_eq!(send("Cache-Control", "max-age=0"), (1, 200));
    assert_eq!(send("Pragma", "no-cache"), (1, 200));
    assert_eq!(send("Range", "bytes=0-1"), (1, 200));
    assert_eq!(send("X-Other", "1"), (0, 200));
}

#[test]
fn vary_keeps_one_response() {
    let site = plain("Cache-Control: max-age=100\r\nVary: X-V\r\n");
    let send = |value: &str| {
        site.with(|r| r.headers.append("X-V", value)).unwrap();
        site.count()
    };
    assert_eq!((send("1"), send("1"), send("2"), send("1")), (1, 0, 1, 1));
    let site = plain("Cache-Control: max-age=100\r\nVary: *\r\n");
    site.get();
    site.get();
    assert_eq!(site.count(), 2);
}

#[test]
fn unsafe_methods_remove_the_response() {
    let site = site(|head| {
        let status = if head.contains("x-fail") {
            "404 Not Found"
        } else {
            "200 OK"
        };
        respond(status, "Cache-Control: max-age=100\r\n", "body")
    });
    for (method, fails, requests) in [
        (Method::Post, false, 2),
        (Method::Delete, false, 2),
        (Method::Post, true, 1),
        (Method::Options, false, 1),
        (Method::Head, false, 0),
    ] {
        site.get();
        site.count();
        site.with(|r| {
            r.method = method.clone();
            if fails {
                r.headers.append("X-Fail", "1");
            }
        })
        .unwrap();
        site.get();
        assert_eq!(site.count(), requests, "{method} {fails}");
    }
}

#[test]
fn a_head_request_is_answered_but_not_stored() {
    let site = site(|head| {
        let mut response = respond("200 OK", "Cache-Control: max-age=100\r\n", "body");
        if head.starts_with("head") {
            response.truncate(response.len() - 4);
        }
        response
    });
    let head = || {
        let response = site.with(|r| r.method = Method::Head).unwrap();
        (site.count(), response.body.len())
    };
    assert_eq!((head(), head()), ((1, 0), (1, 0)));
    site.get();
    site.count();
    assert_eq!(head(), (0, 0));
}

#[test]
fn redirects_are_stored() {
    for (status, headers, requests) in [
        ("301 Moved", "", 1),
        ("308 Moved", "", 1),
        ("302 Found", "", 2),
        ("302 Found", "Cache-Control: max-age=100\r\n", 1),
    ] {
        let headers = format!("Location: /y\r\n{headers}");
        let site = site(move |_| respond(status, &headers, ""));
        assert_eq!(site.get().headers.get("location"), Some("/y"));
        assert_eq!(site.get().headers.get("location"), Some("/y"));
        assert_eq!(site.count(), requests, "{status}");
    }
}

/// A response that no cookie took part in is one for all; cookies separate.
#[test]
fn credentials_separate_where_they_matter() {
    let omit = |r: &mut Request| r.credentials = CredentialsMode::Omit;
    let site = plain("Cache-Control: max-age=100\r\n");
    site.with(omit).unwrap();
    site.get();
    assert_eq!(site.count(), 1);
    // The same with a cookie.
    let site = plain("Cache-Control: max-age=100\r\nSet-Cookie: a=1\r\n");
    let stored = site.get();
    assert!(stored.headers.contains("set-cookie"));
    assert!(!site.get().headers.contains("set-cookie"));
    assert_eq!(site.count(), 1);
    site.with(omit).unwrap();
    assert_eq!(site.count(), 1);
    // The anonymous response is there now and must not answer the other mode.
    site.cache.clear();
    site.with(omit).unwrap();
    site.get();
    assert_eq!(site.count(), 2);
}

/// `Authorization` tells who asks, as a cookie does.
#[test]
fn authorization_separates_the_credentials_modes() {
    let omit = |r: &mut Request| r.credentials = CredentialsMode::Omit;
    let authorize = |r: &mut Request| r.headers.append("Authorization", "x");
    let site = plain("Cache-Control: max-age=100\r\n");
    site.with(authorize).unwrap();
    site.with(omit).unwrap();
    assert_eq!(site.count(), 2);
    // And the anonymous response does not answer a request that says who asks.
    site.cache.clear();
    site.with(omit).unwrap();
    site.with(authorize).unwrap();
    assert_eq!(site.count(), 2);
}

/// A document that another site asks for (its request has no `SameSite=Strict`
/// cookies) does not get the response of the site's own request.
#[test]
fn documents_that_another_site_asks_for_are_apart() {
    let site = plain("Cache-Control: max-age=100\r\n");
    let other = Url::parse("http://other.test/").unwrap().origin();
    for destination in [Destination::Document, Destination::IFrame] {
        let ask = |initiator: Option<Origin>| {
            site.with(|r| {
                r.destination = destination;
                r.initiator = initiator;
            })
            .unwrap();
            site.count()
        };
        let own = || ask(Some(site.origin()));
        let cross = || ask(Some(other.clone()));
        // The user's navigation counts as the site's own.
        assert_eq!((ask(None), own(), cross(), cross(), own()), (1, 0, 1, 0, 0));
        // A change of the resource removes both.
        site.with(|r| {
            r.method = Method::Post;
            r.destination = destination;
        })
        .unwrap();
        site.count();
        assert_eq!((own(), cross()), (1, 1));
        site.cache.clear();
    }
}

/// The user clears the cache while a request is on its way: neither its response
/// nor the old one that a 304 confirms comes back.
#[test]
fn a_clear_counts_for_the_requests_in_flight() {
    let cache: Arc<std::sync::OnceLock<Arc<HttpCache>>> = Arc::default();
    let clearing = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (handle, clears) = (Arc::clone(&cache), Arc::clone(&clearing));
    let site = site(move |head| {
        if clears.load(Ordering::SeqCst) {
            handle.get().unwrap().clear();
        }
        let status = if head.contains("if-none-match") {
            "304 Not Modified"
        } else {
            "200 OK"
        };
        let headers = "Cache-Control: max-age=100\r\nETag: \"t\"\r\n";
        respond(
            status,
            headers,
            if status == "200 OK" { "body" } else { "" },
        )
    });
    cache.set(Arc::clone(&site.cache)).unwrap();
    let whole = || site.get().body;
    let streamed = || {
        let mut body = Vec::new();
        let mut response = site.fetcher.fetch_stream(&site.request("/x")).unwrap();
        response.body.read_to_end(&mut body).unwrap();
        body
    };
    for get in [&whole as &dyn Fn() -> Vec<u8>, &streamed] {
        for confirms in [false, true] {
            clearing.store(false, Ordering::SeqCst);
            site.cache.clear();
            if confirms {
                assert_eq!(get(), b"body");
                site.wait(100);
            }
            clearing.store(true, Ordering::SeqCst);
            assert_eq!(get(), b"body");
            assert_eq!(site.cache.memory_use(), (0, 0));
        }
        // The next request is stored again.
        clearing.store(false, Ordering::SeqCst);
        get();
        assert_eq!(site.cache.memory_use().0, 1);
    }
    // A clear while the page reads the body.
    site.cache.clear();
    let mut response = site.fetcher.fetch_stream(&site.request("/x")).unwrap();
    response.body.read_exact(&mut [0; 2]).unwrap();
    site.cache.clear();
    response.body.read_to_end(&mut Vec::new()).unwrap();
    assert_eq!(site.cache.memory_use(), (0, 0));
}

/// A cached answer sets no cookie again.
#[test]
fn cookies_count_once() {
    let site = plain("Cache-Control: max-age=100\r\nSet-Cookie: a=1\r\n");
    site.get();
    let jar = site.fetcher.cookie_jar().unwrap();
    let request = site.request("/x");
    assert_eq!(jar.cookie_header(&request).as_deref(), Some("a=1"));
    jar.clear();
    site.get();
    assert_eq!((site.count(), jar.cookie_header(&request)), (1, None));
}

#[test]
fn partitions_and_destinations() {
    let site = plain("Cache-Control: max-age=100\r\n");
    site.get();
    site.with(|r| r.partition = Some("http://other.test".into()))
        .unwrap();
    assert_eq!(site.count(), 2);
    // Without a partition the cache has no part in the request.
    for _ in 0..2 {
        site.with(|r| r.partition = None).unwrap();
    }
    assert_eq!(site.count(), 2);
    // A document has its own site.
    for _ in 0..2 {
        site.with(|r| {
            r.destination = Destination::Document;
            r.partition = None;
        })
        .unwrap();
    }
    assert_eq!(site.count(), 1);
    for destination in [Destination::Video, Destination::Audio] {
        site.with(|r| r.destination = destination).unwrap();
    }
    assert_eq!(site.count(), 2);
    // The fragment is not a part of the key.
    site.with(|r| r.url.set_fragment(Some("z"))).unwrap();
    assert_eq!(site.count(), 0);
}

/// A body that may be only a part is shown, not stored.
#[test]
fn damaged_bodies_are_not_stored() {
    let cut = "HTTP/1.1 200 OK\r\nCache-Control: max-age=100\r\nContent-Length: 9\r\nConnection: close\r\n\r\nbody";
    let chunked = "HTTP/1.1 200 OK\r\nCache-Control: max-age=100\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nbody\r\n";
    for response in [cut, chunked] {
        let site = site(move |_| response.to_owned());
        assert_eq!(site.get().body, b"body");
        assert_eq!(site.cache.memory_use().0, 0);
        site.with(|r| r.destination = Destination::Document)
            .unwrap();
        assert_eq!(site.cache.memory_use().0, 0);
        let mut streamed = site.fetcher.fetch_stream(&site.request("/x")).unwrap();
        assert!(streamed.body.read_to_end(&mut Vec::new()).is_err());
        assert_eq!((site.count(), site.cache.memory_use().0), (3, 0));
    }
    // A body without a length ends with the connection.
    let open = "HTTP/1.1 200 OK\r\nCache-Control: max-age=100\r\nConnection: close\r\n\r\nbody";
    let site = site(move |_| open.to_owned());
    site.get();
    assert_eq!(site.cache.memory_use().0, 1);
}

#[test]
fn a_streamed_body_is_stored_at_its_end() {
    let site = plain("Cache-Control: max-age=100\r\nETag: \"t\"\r\n");
    let stream = || {
        let mut streamed = site.fetcher.fetch_stream(&site.request("/x")).unwrap();
        let mut body = Vec::new();
        streamed.body.read_to_end(&mut body).unwrap();
        (streamed.head.status, body)
    };
    // A reader that stops early stores nothing.
    let mut dropped = site.fetcher.fetch_stream(&site.request("/x")).unwrap();
    dropped.body.read_exact(&mut [0; 2]).unwrap();
    drop(dropped);
    assert_eq!(site.cache.memory_use().0, 0);
    assert_eq!(stream(), (200, b"body".to_vec()));
    assert_eq!(stream(), (200, b"body".to_vec()));
    assert_eq!(site.count(), 2);
    site.wait(200);
    assert_eq!(stream(), (200, b"body".to_vec()));
    assert!(site.heads()[0].contains("if-none-match"));
    assert_eq!(stream(), (200, b"body".to_vec()));
    assert_eq!(site.count(), 0);
}

/// A file to save is not stored; a stored one goes to the slot whole.
#[test]
fn downloads() {
    let site = plain("Cache-Control: max-age=100\r\nContent-Disposition: attachment\r\n");
    let save = || {
        let slot = Arc::new(DownloadSlot::new(is_attachment));
        let response = site.with(|r| r.download = Some(Arc::clone(&slot))).unwrap();
        assert_eq!(response.body, [] as [u8; 0]);
        let mut body = Vec::new();
        slot.take().unwrap().body.read_to_end(&mut body).unwrap();
        assert_eq!(body, b"body");
        site.count()
    };
    assert_eq!((save(), site.cache.memory_use().0), (1, 0));
    site.get();
    site.count();
    assert_eq!(save(), 0);
}

/// The checks above the cache see the stored headers as they saw the first
/// ones: without `Access-Control-Allow-Origin` a stored response fails.
#[test]
fn a_stored_response_passes_the_cors_check_again() {
    let site = plain("Cache-Control: max-age=100\r\n");
    let other = Url::parse("http://app.test/").unwrap().origin();
    let send = |mode| {
        let mut request = site.request("/x").with_initiator(Some(other.clone()));
        request.mode = mode;
        request.exposed_to_script = true;
        crate::fetch_following_redirects(&site.fetcher, request)
    };
    assert_eq!(send(RequestMode::NoCors).unwrap().status, 0);
    assert!(matches!(send(RequestMode::Cors), Err(NetError::Cors(_))));
    assert_eq!(site.count(), 1);
}
