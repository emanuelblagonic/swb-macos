//! The rules of RFC 9111 for one response: whether it may be stored, how long
//! it is fresh, how old it is, and what a 304 changes in it.
//!
//! <https://httpwg.org/specs/rfc9111.html>
//!
//! The cache is private, so `private` and `s-maxage` have no effect. Times are
//! in seconds since the Unix epoch.

use sha2::{Digest, Sha256};

use crate::cookies::parse_date;
use crate::headers::Headers;

/// The part of the age at the last change for which a response without a
/// lifetime of its own is fresh (RFC 9111 §4.2.2 suggests a tenth; Chromium
/// does the same).
const HEURISTIC_PART: u64 = 10;

/// A lifetime that never ends, also for a `max-age` that does not fit
/// (RFC 9111 §1.2.2).
const FOREVER: u64 = 1 << 31;

/// The headers that a 304 does not change: they describe the stored body or
/// the connection (RFC 9111 §3.2), or are never stored ([`stored_headers`]).
const NOT_UPDATED: [&str; 11] = [
    "connection",
    "content-encoding",
    "content-length",
    "content-md5",
    "content-range",
    "keep-alive",
    "proxy-authenticate",
    "proxy-connection",
    "set-cookie",
    "transfer-encoding",
    "upgrade",
];

/// The directives of `Cache-Control` that the cache follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CacheControl {
    pub(crate) no_store: bool,
    pub(crate) no_cache: bool,
    pub(crate) must_revalidate: bool,
    pub(crate) max_age: Option<u64>,
    pub(crate) stale_while_revalidate: Option<u64>,
}

impl CacheControl {
    /// Reads the `Cache-Control` fields of `headers`. `Pragma: no-cache`
    /// counts as `no-cache`, in a response too and also beside `max-age`
    /// (measured in Chromium).
    pub(crate) fn of(headers: &Headers) -> CacheControl {
        let mut control = CacheControl::default();
        for value in headers.get_all("cache-control") {
            for directive in split_list(value) {
                control.add(directive);
            }
        }
        let mut pragma = headers.get_all("pragma").flat_map(|v| v.split(','));
        control.no_cache |= pragma.any(|v| v.trim().eq_ignore_ascii_case("no-cache"));
        control
    }

    fn add(&mut self, directive: &str) {
        let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
        // The first of several values counts. One that is no number makes the
        // response stale (RFC 9111 §4.2.1).
        let seconds = || {
            let digits = value.trim().trim_matches('"');
            let number = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
            number.then(|| digits.parse().unwrap_or(FOREVER).min(FOREVER))
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "no-store" => self.no_store = true,
            // Also with a list of fields: the whole response is validated.
            "no-cache" => self.no_cache = true,
            "must-revalidate" => self.must_revalidate = true,
            "max-age" => {
                self.max_age.get_or_insert(seconds().unwrap_or(0));
            }
            "stale-while-revalidate" => {
                self.stale_while_revalidate = self.stale_while_revalidate.or_else(seconds);
            }
            _ => {}
        }
    }
}

/// The items of a list; a comma in a quoted string does not separate.
fn split_list(value: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    value
        .split(move |c: char| {
            if c == '"' {
                quoted = !quoted;
            }
            c == ',' && !quoted
        })
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

/// True if a response to a `GET` with this head may be stored. A status that
/// is not cacheable by default needs a lifetime of its own.
///
/// <https://httpwg.org/specs/rfc9111.html#response.cacheability>
pub(crate) fn may_store(status: u16, headers: &Headers) -> bool {
    let control = CacheControl::of(headers);
    if control.no_store || !(200..600).contains(&status) || matches!(status, 206 | 304) {
        return false;
    }
    is_cacheable_by_default(status) || control.max_age.is_some() || headers.contains("expires")
}

/// The statuses that RFC 9110 §15.1 calls heuristically cacheable (not 206).
fn is_cacheable_by_default(status: u16) -> bool {
    matches!(
        status,
        200 | 203 | 204 | 300 | 301 | 308 | 404 | 405 | 410 | 414 | 501
    )
}

/// How long a response is fresh after it was made, in seconds.
///
/// <https://httpwg.org/specs/rfc9111.html#calculating.freshness.lifetime>
pub(crate) fn lifetime(status: u16, headers: &Headers, response_time: u64) -> u64 {
    let control = CacheControl::of(headers);
    if control.no_cache || varies_on_everything(headers) {
        return 0;
    }
    if let Some(max_age) = control.max_age {
        return max_age;
    }
    let date = date_of(headers, "date").unwrap_or(response_time);
    if headers.contains("expires") {
        // Also a value that is no date, such as `0`, means "expired".
        return date_of(headers, "expires").map_or(0, |expires| expires.saturating_sub(date));
    }
    if control.must_revalidate {
        return 0;
    }
    if matches!(status, 300 | 301 | 308 | 410) {
        return FOREVER;
    }
    if !matches!(status, 200 | 203) {
        return 0;
    }
    date_of(headers, "last-modified")
        .map_or(0, |changed| date.saturating_sub(changed) / HEURISTIC_PART)
}

/// The age of a response at `now`.
///
/// <https://httpwg.org/specs/rfc9111.html#age.calculations>
pub(crate) fn age(headers: &Headers, request_time: u64, response_time: u64, now: u64) -> u64 {
    let apparent = date_of(headers, "date").map_or(0, |date| response_time.saturating_sub(date));
    let given: u64 = headers
        .get("age")
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0);
    let delay = response_time.saturating_sub(request_time);
    apparent
        .max(given.saturating_add(delay))
        .saturating_add(now.saturating_sub(response_time))
}

/// A date field; `None` if it is missing or no date.
fn date_of(headers: &Headers, name: &str) -> Option<u64> {
    parse_date(headers.get(name)?).and_then(|time| u64::try_from(time).ok())
}

/// The headers of a response as the cache keeps them: without `Set-Cookie`,
/// which counts once, when the response arrives.
pub(crate) fn stored_headers(headers: &Headers) -> Headers {
    let mut stored = headers.clone();
    stored.remove("set-cookie");
    stored
}

/// Puts the headers of a 304 into those of the stored response.
///
/// <https://httpwg.org/specs/rfc9111.html#update>
pub(crate) fn update(stored: &mut Headers, validated: &Headers) {
    let fresh: Vec<(&str, &str)> = validated
        .iter()
        .filter(|(name, _)| !NOT_UPDATED.contains(name))
        .collect();
    for (name, _) in &fresh {
        stored.remove(name);
    }
    // The `Age` of the old answer says nothing about the new one.
    stored.remove("age");
    for (name, value) in fresh {
        stored.append(name, value);
    }
}

fn vary_names(headers: &Headers) -> impl Iterator<Item = &str> {
    headers
        .get_all("vary")
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn varies_on_everything(headers: &Headers) -> bool {
    vary_names(headers).any(|name| name == "*")
}

/// What the headers `sent` of a request have in the fields that `Vary` of the
/// response `headers` names: a hash, because `Cookie` can be one of them and
/// the cache is also on the disk. `None` without `Vary`.
///
/// <https://httpwg.org/specs/rfc9111.html#caching.negotiated.responses>
pub(crate) fn vary_hash(headers: &Headers, sent: &Headers) -> Option<String> {
    let mut names: Vec<String> = vary_names(headers).map(str::to_ascii_lowercase).collect();
    if names.is_empty() {
        return None;
    }
    names.sort_unstable();
    names.dedup();
    let mut hash = Sha256::new();
    for name in &names {
        hash.update(name.as_bytes());
        for value in sent.get_all(name) {
            hash.update(b"\n");
            hash.update(value.trim().as_bytes());
        }
        hash.update(b"\0");
    }
    Some(hex(&hash.finalize()))
}

/// `bytes` in hexadecimal digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // A write to a string does not fail.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sun, 06 Nov 1994 08:49:37 GMT.
    const DATE: u64 = 784_111_777;
    const DATE_TEXT: &str = "Sun, 06 Nov 1994 08:49:37 GMT";

    fn headers(list: &[(&str, &str)]) -> Headers {
        list.iter().copied().collect()
    }

    fn life(status: u16, list: &[(&str, &str)]) -> u64 {
        lifetime(status, &headers(list), DATE)
    }

    #[test]
    fn directives_are_read_in_any_form() {
        let control = |value| CacheControl::of(&headers(&[("cache-control", value)]));
        let read = control("Public, MAX-AGE=\"60\" , must-revalidate, stale-while-revalidate=5");
        assert_eq!(read.max_age, Some(60));
        assert_eq!(read.stale_while_revalidate, Some(5));
        assert!(read.must_revalidate && !read.no_cache && !read.no_store);
        assert!(control("private=\"a, no-store\", no-cache=\"x\"").no_cache);
        assert!(!control("private=\"a, no-store\"").no_store);
        assert_eq!(control("max-age=1, max-age=9").max_age, Some(1));
        assert_eq!(control("max-age=x").max_age, Some(0));
        assert_eq!(control("max-age=-1").max_age, Some(0));
        assert_eq!(
            control("max-age=99999999999999999999999").max_age,
            Some(FOREVER)
        );
        assert_eq!(control("max-age").max_age, Some(0));
        let pragma = [("pragma", "x, No-Cache")];
        assert!(CacheControl::of(&headers(&pragma)).no_cache);
        let both = [("pragma", "no-cache"), ("cache-control", "max-age=5")];
        assert!(CacheControl::of(&headers(&both)).no_cache);
    }

    #[test]
    fn what_may_be_stored() {
        assert!(may_store(200, &headers(&[])));
        assert!(may_store(301, &headers(&[])) && may_store(404, &headers(&[])));
        assert!(!may_store(302, &headers(&[])) && !may_store(500, &headers(&[])));
        let max_age = headers(&[("cache-control", "max-age=5")]);
        assert!(may_store(302, &max_age) && may_store(500, &max_age));
        assert!(!may_store(206, &max_age) && !may_store(304, &max_age));
        assert!(!may_store(
            200,
            &headers(&[("cache-control", "max-age=5, no-store")])
        ));
    }

    #[test]
    fn lifetimes() {
        assert_eq!(
            life(200, &[("cache-control", "max-age=5"), ("expires", "0")]),
            5
        );
        assert_eq!(
            life(
                200,
                &[
                    ("date", DATE_TEXT),
                    ("expires", "Sunday, 06-Nov-94 08:50:37 GMT")
                ]
            ),
            60
        );
        assert_eq!(life(200, &[("expires", "Sun Nov  6 08:49:47 1994")]), 10);
        assert_eq!(
            life(200, &[("expires", "0"), ("last-modified", "1 Jan 1990")]),
            0
        );
        assert_eq!(life(200, &[]), 0);
        // Ten days old: fresh for one.
        let changed = [("last-modified", "Thu, 27 Oct 1994 08:49:37 GMT")];
        assert_eq!(life(200, &changed), 86_400);
        assert_eq!(life(404, &changed), 0);
        let strict = [changed[0], ("cache-control", "must-revalidate")];
        assert_eq!(life(200, &strict), 0);
        assert_eq!(life(301, &[]), FOREVER);
        assert_eq!(life(302, &[]), 0);
        let everything = [("vary", "a, *"), ("cache-control", "max-age=5")];
        assert_eq!(life(200, &everything), 0);
        // A change in the future is no age.
        assert_eq!(life(200, &[("last-modified", "1 Jan 2050 00:00:00")]), 0);
    }

    #[test]
    fn ages() {
        assert_eq!(age(&headers(&[]), 100, 103, 110), 10);
        assert_eq!(age(&headers(&[("age", "50")]), 100, 103, 110), 60);
        assert_eq!(age(&headers(&[("age", "x")]), 100, 100, 100), 0);
        let late = headers(&[("date", DATE_TEXT)]);
        assert_eq!(age(&late, DATE + 20, DATE + 20, DATE + 25), 25);
        // The clock went back.
        assert_eq!(age(&headers(&[]), 100, 100, 50), 0);
        assert_eq!(
            age(&headers(&[("age", "18446744073709551615")]), 1, 5, u64::MAX),
            u64::MAX
        );
    }

    #[test]
    fn a_304_updates_the_headers_but_not_those_of_the_body() {
        let mut stored = headers(&[
            ("content-length", "9"),
            ("cache-control", "max-age=1"),
            ("x-a", "1"),
            ("x-a", "2"),
            ("etag", "\"a\""),
            ("age", "9"),
        ]);
        update(
            &mut stored,
            &headers(&[
                ("content-length", "0"),
                ("cache-control", "max-age=7"),
                ("x-a", "3"),
                ("set-cookie", "a=1"),
            ]),
        );
        assert_eq!(stored.get("content-length"), Some("9"));
        assert_eq!(stored.get("cache-control"), Some("max-age=7"));
        assert_eq!(stored.get_all("x-a").collect::<Vec<_>>(), ["3"]);
        assert!(!stored.contains("set-cookie") && !stored.contains("age"));
        assert_eq!(stored.get("etag"), Some("\"a\""));
    }

    #[test]
    fn vary_compares_the_named_headers() {
        let varies = headers(&[("vary", "Cookie, X-V")]);
        let hash = |list| vary_hash(&varies, &headers(list));
        assert_eq!(
            hash(&[("x-v", "1"), ("a", "1")]),
            hash(&[("a", "2"), ("X-V", " 1")])
        );
        assert_ne!(hash(&[("x-v", "1")]), hash(&[("x-v", "2")]));
        assert_ne!(hash(&[("x-v", "1")]), hash(&[("cookie", "1")]));
        assert_ne!(hash(&[]), hash(&[("x-v", "")]));
        assert_eq!(vary_hash(&headers(&[]), &headers(&[("x-v", "1")])), None);
    }
}
