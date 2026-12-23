//! Tests of the table of the cache; the behaviour with a server is in
//! `network/cached/tests.rs`.

use std::time::{Duration, Instant};

use super::*;

pub(super) fn key(url: &str) -> CacheKey {
    let mut request = Request::get(Url::parse(url).unwrap(), Destination::Image);
    request.partition = Some("https://top.test".into());
    CacheKey::of(&request).unwrap()
}

pub(super) fn stored(url: &str, body: &[u8]) -> Arc<Stored> {
    Arc::new(Stored {
        url: Url::parse(url).unwrap(),
        status: 200,
        headers: [("Cache-Control", "max-age=9"), ("X-A", "\u{e9}\"")]
            .into_iter()
            .collect(),
        body: Arc::new(body.to_vec()),
        request_time: 100,
        response_time: 101,
        vary: None,
        personal: false,
    })
}

#[test]
fn the_least_recently_used_response_goes_first() {
    let url = |n: usize| format!("https://a.test/{n}");
    let cost = stored(&url(0), &[0; 1000]).cost();
    let cache = HttpCache::new(Limits {
        memory: 3 * cost,
        entry: 2000,
    });
    let has = |n: usize| cache.find(&key(&url(n)), &Headers::new()).is_some();
    for n in 0..3 {
        cache.store(&key(&url(n)), stored(&url(n), &[0; 1000]), 0);
    }
    assert!(has(0));
    cache.store(&key(&url(3)), stored(&url(3), &[0; 1000]), 0);
    assert_eq!([has(0), has(1), has(2), has(3)], [true, false, true, true]);
    assert_eq!(cache.memory_use(), (3, 3 * cost));
    // Another response for the same key takes its place; one that is too
    // large only removes it.
    cache.store(&key(&url(0)), stored(&url(0), &[0; 10]), 0);
    assert_eq!(cache.memory_use(), (3, 3 * cost - 990));
    cache.store(&key(&url(0)), stored(&url(0), &[0; 2001]), 0);
    assert!(!has(0));
    cache.clear();
    assert_eq!(cache.memory_use(), (0, 0));
}

/// 100,000 responses of a hostile page: bounded, and no quadratic work.
#[test]
fn many_responses_stay_in_the_limit() {
    let cache = HttpCache::new(Limits {
        memory: 4 << 20,
        entry: 1 << 20,
    });
    let start = Instant::now();
    for n in 0..100_000 {
        let url = format!("https://a.test/{n}");
        cache.store(&key(&url), stored(&url, b"x"), 0);
    }
    let (entries, bytes) = cache.memory_use();
    assert!(entries > 1000 && bytes <= 4 << 20, "{entries} {bytes}");
    assert!(start.elapsed() < Duration::from_secs(60));
}
