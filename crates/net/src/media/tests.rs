//! Tests of the media byte source against the local test server
//! ([`crate::test_server`]) and the replay of fixtures. No network.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::fetch::Fetcher;
use crate::fixture::ReplayFetcher;
use crate::loader::Loader;
use crate::network::NetworkFetcher;
use crate::request::{CredentialsMode, Destination, RequestMode};
use crate::test_server::{Body, Lie, Route, TestServer, pattern, pattern_byte};
use crate::test_util::TempDir;

const MIB: usize = 1 << 20;

fn loader_for(fetcher: Arc<dyn Fetcher>) -> Loader {
    Loader::new(fetcher, 1, Arc::new(|| {}))
}

fn loader() -> Loader {
    loader_for(Arc::new(NetworkFetcher::without_proxy()))
}

fn request(url: Url) -> Request {
    Request::get(url, Destination::Video)
}

fn options(cache: usize, keep_behind: usize, read_ahead: ReadAhead) -> MediaOptions {
    MediaOptions {
        cache_bytes: cache,
        keep_behind_bytes: keep_behind,
        read_ahead,
    }
}

/// Waits until `condition` holds.
fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < deadline, "timeout: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn read_exact(resource: &mut MediaResource, n: usize) -> Vec<u8> {
    let mut data = vec![0; n];
    let mut filled = 0;
    while filled < n {
        let got = resource.read(&mut data[filled..]).unwrap();
        assert!(got > 0, "the resource ended at {filled} of {n}");
        filled += got;
    }
    data
}

fn read_to_end(resource: &mut MediaResource) -> Vec<u8> {
    let mut data = Vec::new();
    let mut buf = vec![0; 40_000];
    loop {
        match resource.read(&mut buf).unwrap() {
            0 => return data,
            n => data.extend_from_slice(&buf[..n]),
        }
    }
}

fn is_pattern(offset: u64, bytes: &[u8]) -> bool {
    bytes
        .iter()
        .enumerate()
        .all(|(i, &b)| b == pattern_byte(offset + i as u64))
}

fn ranges(server: &TestServer) -> Vec<String> {
    server
        .requests()
        .iter()
        .map(|r| format!("{} {}", r.path, r.range.clone().unwrap_or_default()))
        .collect()
}

#[test]
fn the_first_request_asks_for_bytes_from_zero_and_the_whole_file_reads() {
    let server = TestServer::start(vec![("/v.mp4", Route::bytes(pattern(300_000)))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(resource.size(), Some(300_000));
    assert_eq!(read_to_end(&mut resource), pattern(300_000));
    assert_eq!(read_exact_at_end(&mut resource), 0);
    let log = server.requests();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].range.as_deref(), Some("bytes=0-"));
    assert_eq!(
        log[0].headers.get("accept-encoding").map(String::as_str),
        Some("identity")
    );
    assert!(resource.handle().stats().seekable);
}

fn read_exact_at_end(resource: &mut MediaResource) -> usize {
    resource.read(&mut [0; 10]).unwrap()
}

#[test]
fn seeks_inside_the_cache_send_no_request() {
    let server = TestServer::start(vec![("/v.mp4", Route::bytes(pattern(300_000)))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(read_exact(&mut resource, 200_000), pattern(200_000));
    assert_eq!(resource.seek(1000).unwrap(), 1000);
    assert_eq!(read_exact(&mut resource, 100), pattern(1100)[1000..]);
    assert_eq!(resource.seek(299_900).unwrap(), 299_900);
    assert_eq!(read_to_end(&mut resource), pattern(300_000)[299_900..]);
    // Past the end reads nothing.
    assert_eq!(resource.seek(1 << 40).unwrap(), 1 << 40);
    assert_eq!(read_exact_at_end(&mut resource), 0);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_far_seek_opens_a_request_at_the_block_boundary() {
    let server = TestServer::start(vec![("/v.mp4", Route::new(Body::Pattern(32 * MIB as u64)))]);
    let loader = loader();
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    assert_eq!(resource.size(), Some(32 * MIB as u64));
    assert!(is_pattern(0, &read_exact(&mut resource, 100)));
    // 20 MiB + 5 bytes: the request starts at the block, the read at the byte.
    let target = 20 * MIB as u64 + 5;
    resource.seek(target).unwrap();
    assert!(is_pattern(target, &read_exact(&mut resource, 1000)));
    let log = ranges(&server);
    assert_eq!(log[0], "/v.mp4 bytes=0-");
    assert_eq!(log.last().unwrap(), &format!("/v.mp4 bytes={}-", 20 * MIB));
    // Back to the start: the first blocks are within the cache or fetched
    // again at their own boundary.
    resource.seek(3).unwrap();
    assert!(is_pattern(3, &read_exact(&mut resource, 5000)));
    for line in ranges(&server) {
        let from: u64 = line
            .split("bytes=")
            .nth(1)
            .unwrap()
            .trim_end_matches('-')
            .parse()
            .unwrap();
        assert_eq!(from % BLOCK as u64, 0, "{line}");
    }
}

#[test]
fn the_request_ends_when_the_cache_holds_enough_and_a_new_one_opens_later() {
    let server = TestServer::start(vec![("/v.mp4", Route::new(Body::Pattern(64 * MIB as u64)))]);
    let loader = loader();
    let opts = options(16 * MIB, 4 * MIB, ReadAhead::Bytes(2 * MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    let handle = resource.handle();
    assert!(is_pattern(0, &read_exact(&mut resource, 10)));
    // The job stops at the target: 2 MiB (and one block), not the 64 MiB.
    wait_for("the read-ahead target", || {
        handle.stats().cached_bytes >= 2 * MIB
    });
    thread::sleep(Duration::from_millis(100));
    let stats = handle.stats();
    assert!(stats.cached_bytes <= 2 * MIB + 2 * BLOCK, "{stats:?}");
    assert_eq!(stats.requests, 1);
    // The reader comes within half of the target: a second request, at a
    // block boundary after the first one's end.
    let mut at = 10;
    while handle.stats().requests < 2 {
        assert!(is_pattern(at, &read_exact(&mut resource, 50_000)));
        at += 50_000;
        assert!(at < 4 * MIB as u64, "no second request");
    }
    wait_for("the second request", || server.requests().len() == 2);
    let log = ranges(&server);
    let second: u64 = log[1]
        .split("bytes=")
        .nth(1)
        .unwrap()
        .trim_end_matches('-')
        .parse()
        .unwrap();
    assert!(
        second >= 2 * MIB as u64 && second.is_multiple_of(BLOCK as u64),
        "{log:?}"
    );
    // The cache stays within its limit while the whole body is read.
    while at < 40 * MIB as u64 {
        assert!(is_pattern(at, &read_exact(&mut resource, 64 * 1024)));
        at += 64 * 1024;
    }
    assert!(
        handle.stats().peak_cached_bytes <= 16 * MIB,
        "{:?}",
        handle.stats()
    );
}

#[test]
fn read_ahead_in_seconds_uses_the_bit_rate_and_the_limits() {
    let server = TestServer::start(vec![("/v.mp4", Route::new(Body::Pattern(40 * MIB as u64)))]);
    let loader = loader();
    // 40 MiB over 40 s is 1 MiB/s: 3 s are 3 MiB.
    let mut resource = loader.open_media_with(
        request(server.url("/v.mp4")),
        options(32 * MIB, 4 * MIB, ReadAhead::METADATA),
    );
    let handle = resource.handle();
    handle.set_duration(Some(40.0));
    assert_eq!(resource.size(), Some(40 * MIB as u64));
    read_exact(&mut resource, 1);
    wait_for("3 MiB", || handle.stats().cached_bytes >= 3 * MIB);
    thread::sleep(Duration::from_millis(100));
    assert!(
        handle.stats().cached_bytes <= 3 * MIB + 2 * BLOCK,
        "{:?}",
        handle.stats()
    );
    // A target above the cache limit (minus the kept bytes) is clamped.
    handle.set_read_ahead(ReadAhead::Seconds(1000.0));
    wait_for("the clamped target", || {
        handle.stats().cached_bytes >= 28 * MIB
    });
    thread::sleep(Duration::from_millis(100));
    assert!(
        handle.stats().cached_bytes <= 28 * MIB + 2 * BLOCK,
        "{:?}",
        handle.stats()
    );
}

#[test]
fn cancel_from_another_thread_ends_a_blocked_read_at_once() {
    // The body stalls after 1,000 bytes: they are readable (a partial
    // block), the next read waits.
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(300_000)).stalling_after(1000),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(resource.size(), Some(300_000));
    assert_eq!(read_exact(&mut resource, 1000), pattern(1000));
    let handle = resource.handle();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        handle.cancel();
        Instant::now()
    });
    let start = Instant::now();
    let error = resource.read(&mut [0; 100]).unwrap_err();
    let ended = Instant::now();
    let cancelled_at = canceller.join().unwrap();
    assert!(
        start.elapsed() >= Duration::from_millis(150),
        "the read waited"
    );
    assert!(ended.duration_since(cancelled_at) < Duration::from_millis(500));
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    // Later calls fail at once, too.
    assert!(resource.read(&mut [0; 100]).is_err());
    assert!(resource.seek(5).is_err());
}

#[test]
fn cancel_while_the_server_does_not_answer() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(1000)).holding_headers(Duration::from_secs(60)),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    assert!(!handle.wait_open(Duration::from_millis(100)));
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        handle.cancel();
    });
    let start = Instant::now();
    assert_eq!(resource.size(), None);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(resource.read(&mut [0; 10]).is_err());
    canceller.join().unwrap();
}

#[test]
fn a_cancelled_request_gives_its_place_in_the_pool_to_the_next() {
    let stalled = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(1000)).holding_headers(Duration::from_secs(60)),
    )]);
    let good = TestServer::start(vec![("/v.mp4", Route::bytes(pattern(1000)))]);
    let loader = loader();
    let blocked: Vec<MediaResource> = (0..pool::MAX_THREADS)
        .map(|_| loader.open_media(request(stalled.url("/v.mp4"))))
        .collect();
    wait_for("16 connections", || {
        stalled.requests().len() == pool::MAX_THREADS
    });
    let mut waiting = loader.open_media(request(good.url("/v.mp4")));
    assert!(!waiting.handle().wait_open(Duration::from_millis(200)));
    blocked[0].cancel();
    assert!(waiting.handle().wait_open(Duration::from_secs(10)));
    assert_eq!(read_to_end(&mut waiting), pattern(1000));
}

#[test]
fn a_server_without_range_gives_a_stream_that_cannot_seek() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(200_000)).without_ranges(),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(resource.size(), None);
    let error = resource.seek(10).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert_eq!(read_to_end(&mut resource), pattern(200_000));
    assert!(!resource.handle().stats().seekable);
    // The request still asked for a range.
    assert_eq!(ranges(&server), ["/v.mp4 bytes=0-"]);
}

/// A stream goes back to bytes that the cache still holds, and reads on
/// from there to the end; it does not go ahead, and it does not go back to
/// bytes that the cache dropped.
#[test]
fn a_stream_goes_back_within_its_cache() {
    let len = 300_000;
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(len)).without_ranges(),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(read_exact(&mut resource, 200_000), pattern(200_000));
    assert_eq!(resource.seek(70_000).unwrap(), 70_000);
    assert_eq!(read_to_end(&mut resource), pattern(len)[70_000..]);
    // The end was read: back to the start, and not past the end.
    assert_eq!(resource.seek(0).unwrap(), 0);
    let ahead = resource.seek(1).unwrap_err();
    assert_eq!(ahead.kind(), io::ErrorKind::Unsupported);
    assert_eq!(read_to_end(&mut resource), pattern(len));
    assert_eq!(resource.size(), None);
    assert_eq!(ranges(&server), ["/v.mp4 bytes=0-"]);

    // A cache smaller than the resource: its first blocks are gone.
    let opts = options(4 * BLOCK, BLOCK, ReadAhead::Bytes(BLOCK as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    assert_eq!(read_to_end(&mut resource), pattern(len));
    let gone = resource.seek(0).unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::Unsupported);
    let near = len as u64 - 1000;
    assert_eq!(resource.seek(near).unwrap(), near);
    assert_eq!(read_to_end(&mut resource), pattern(len)[len - 1000..]);
}

/// M14 feature 6a (probe `fetch-ignore-range-accept-ranges-*`): Chromium
/// seeks in a resource that the server sends as a 200 with `Accept-Ranges:
/// bytes` and a `Content-Length`. It sends `bytes=N-`, gets the whole body
/// and uses it.
#[test]
fn a_200_that_claims_ranges_seeks_by_reading_the_whole_body_again() {
    let len = 6 * MIB + 12_345;
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(len))
            .without_ranges()
            .with_header("Accept-Ranges", "bytes"),
    )]);
    let loader = loader();
    // A cache that cannot hold the file, so that a far seek needs a request.
    let opts = options(2 * MIB, MIB / 4, ReadAhead::Bytes(MIB as u64 / 2));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    // The size is the `Content-Length`; the resource seeks.
    assert_eq!(resource.size(), Some(len as u64));
    assert!(resource.handle().stats().seekable);
    assert_eq!(read_exact(&mut resource, 3 * MIB), pattern(3 * MIB));
    // A seek far ahead: the bytes arrive from the whole body, in order.
    let target = 5 * MIB + 100;
    assert_eq!(resource.seek(target as u64).unwrap(), target as u64);
    assert_eq!(
        read_exact(&mut resource, 5000),
        pattern(target + 5000)[target..]
    );
    // A seek back to the start of the file (its blocks are gone).
    resource.seek(0).unwrap();
    assert_eq!(read_exact(&mut resource, 3000), pattern(3000));
    // The far seek ahead reads on in the running body (it reaches any
    // block ahead by reading); the seek back opens a request. The server
    // answers each with the whole body (a 200), and the job uses it.
    let log = ranges(&server);
    assert!(log.iter().all(|r| r.contains("bytes=")), "{log:?}");
    // The first request, the ones that the read-ahead reopens and the one
    // of the seek back (a handful, as the threads' timing decides); a far
    // block ahead does not replace the running job: without that rule each
    // read reopened the body, hundreds of requests.
    assert!((2..=8).contains(&log.len()), "{log:?}");
    assert!((2..=8).contains(&resource.handle().stats().requests));
}

/// M14 feature 6a (second delta review, finding 4): the bound of discarded
/// bytes is per seek. Many far seeks in a file of a few MB, each of which
/// reads the body again from byte 0, all succeed: the bytes that they
/// discard together are over the bound of one seek (`MAX_DISCARDED_BYTES`)
/// and over four times the size (the earlier bound of the resource).
#[test]
fn many_far_seeks_on_a_server_that_ignores_range_all_succeed() {
    let len = 6 * MIB + 777;
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(len))
            .without_ranges()
            .with_header("Accept-Ranges", "bytes"),
    )]);
    let loader = loader();
    let opts = options(2 * MIB, MIB / 4, ReadAhead::Bytes(MIB as u64 / 2));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    assert_eq!(read_exact(&mut resource, 3 * MIB), pattern(3 * MIB));
    // Each far seek ahead discards about 5 MiB: 60 of them are over 300 MiB.
    for round in 0..120usize {
        // Far ahead and back to the start, alternately.
        let target = if round % 2 == 0 {
            5 * MIB + 1000 + round
        } else {
            round
        };
        assert_eq!(resource.seek(target as u64).unwrap(), target as u64);
        assert_eq!(
            read_exact(&mut resource, 3000),
            pattern(target + 3000)[target..],
            "round {round}"
        );
    }
    let sent = server.bytes_sent();
    // The premise of the test: the server sent more than one seek may
    // discard.
    assert!(sent > MAX_DISCARDED_BYTES, "{sent} bytes sent");
}

/// M14 feature 6a (review N3): a server that ignores `Range` and claims a
/// length that it does not have (1 GiB, with bytes without an end). A seek
/// far into the claimed length reads the body from byte 0 and discards it
/// up to the bound of one seek (`MAX_DISCARDED_BYTES`), then the resource
/// fails: it does not read 900 MiB.
#[test]
fn a_lying_length_costs_a_bounded_number_of_discarded_bytes() {
    const CLAIMED: u64 = 1 << 30;
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::new(Body::Endless)
            .without_ranges()
            .with_header("Accept-Ranges", "bytes")
            .with_header("Content-Length", &CLAIMED.to_string()),
    )]);
    let loader = loader();
    let opts = options(2 * MIB, MIB / 4, ReadAhead::Bytes(MIB as u64 / 2));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    assert_eq!(resource.size(), Some(CLAIMED));
    assert_eq!(read_exact(&mut resource, 1000), pattern(1000));
    let target = 900 << 20;
    // The seek fails at once when the server's rate (M16 step 3b2) puts
    // the target over `REACH_MAX_SECONDS`; else the read fails at the bound.
    let mut buf = [0u8; 100];
    let error = match resource.seek(target) {
        Err(error) => Err(error),
        Ok(at) => {
            assert_eq!(at, target);
            resource.read(&mut buf)
        }
    };
    assert!(error.is_err(), "{error:?}");
    let sent = server.bytes_sent();
    // The bound, the blocks of the first request, and what the sockets
    // held when the jobs stopped.
    assert!(
        sent < MAX_DISCARDED_BYTES + 64 * MIB as u64,
        "{sent} bytes sent"
    );
}

/// M16 step 3b2: a server that ignores `Range` and sends at the pace of the
/// media (a recording of a live source behind a `Content-Length`). A seek far
/// ahead would read and discard for longer than `REACH_MAX_SECONDS`: it fails
/// at once, as its own error. The resource, the job and the body go on: the
/// reads continue from where they were, a near seek works, and no second
/// request was sent (the MP3 demuxer's probe of a tag at the end of the file
/// must fail and let it open).
#[test]
fn a_far_seek_on_a_paced_server_that_ignores_range_fails_and_the_reads_go_on() {
    let len = 6 * MIB;
    let server = TestServer::start(vec![(
        "/v.mp3",
        Route::bytes(pattern(len))
            .without_ranges()
            .with_header("Accept-Ranges", "bytes")
            // 16 KiB per 40 ms: 400 kB/s, 15 s for the 6 MiB.
            .paced(Duration::from_millis(40)),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp3")));
    assert_eq!(resource.size(), Some(len as u64));
    assert_eq!(read_exact(&mut resource, 40_000), pattern(40_000));
    let began = Instant::now();
    let error = resource.seek(len as u64 - 128).unwrap_err();
    // It waits for the sample of the rate (at most `REACH_SAMPLE_WAIT`),
    // not for the body.
    assert!(began.elapsed() < Duration::from_secs(4), "{error}");
    // The position did not move; the body goes on.
    assert_eq!(
        read_exact(&mut resource, 5000),
        pattern(45_000)[40_000..],
        "{error}"
    );
    // A seek that the body reaches in a short time works.
    let near = 40_000 + 200_000;
    assert_eq!(resource.seek(near as u64).unwrap(), near as u64);
    assert_eq!(
        read_exact(&mut resource, 3000),
        pattern(near + 3000)[near..]
    );
    assert_eq!(ranges(&server), ["/v.mp3 bytes=0-"]);
    assert_eq!(resource.handle().stats().requests, 1);
}

/// M16 step 3b2: the same far seek on a fast server that ignores `Range`
/// (M14 feature 6a) is not failed: the rate puts the target within
/// `REACH_MAX_SECONDS`, and the job reads and discards up to it.
#[test]
fn a_far_seek_on_a_fast_server_that_ignores_range_still_seeks() {
    let len = 20 * MIB;
    let server = TestServer::start(vec![(
        "/v.mp3",
        Route::bytes(pattern(len))
            .without_ranges()
            .with_header("Accept-Ranges", "bytes"),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp3")));
    assert_eq!(read_exact(&mut resource, 40_000), pattern(40_000));
    let target = len - 128;
    assert_eq!(resource.seek(target as u64).unwrap(), target as u64);
    assert_eq!(read_exact(&mut resource, 128), pattern(len)[target..]);
}

/// M14 feature 6a: the owner's notify and the `idle` flag of the stats (the
/// element's `suspend` event and the wake-up of its page).
#[test]
fn the_owner_is_notified_and_the_resource_goes_idle_when_the_cache_holds_enough() {
    let server = TestServer::start(vec![("/v.mp4", Route::bytes(pattern(300_000)))]);
    let loader = loader();
    let resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    let notified = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&notified);
    handle.set_notify(Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    // Nobody reads: the job reads the whole small file (below the least
    // read-ahead) and ends.
    wait_for("the resource is idle", || {
        let stats = handle.stats();
        stats.idle && stats.cached_bytes >= 300_000
    });
    assert!(notified.load(Ordering::Relaxed) > 0);
    // Files and memory are idle at once.
    assert!(
        MediaResource::from_bytes(vec![1u8; 10])
            .handle()
            .stats()
            .idle
    );
}

#[test]
fn an_endless_stream_stays_within_its_memory_and_ends_with_the_reader() {
    let server = TestServer::start(vec![("/v.mp4", Route::new(Body::Endless))]);
    let loader = loader();
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    let handle = resource.handle();
    // Nothing reads: the job waits when the window of a live stream is full
    // (M16 step 3a: 64 KiB before the owner has told the rate).
    assert!(is_pattern(0, &read_exact(&mut resource, 10)));
    wait_for("the window", || handle.stats().idle);
    thread::sleep(Duration::from_millis(200));
    assert!(
        handle.stats().cached_bytes <= 64 * 1024 + 2 * BLOCK,
        "{:?}",
        handle.stats()
    );
    // Reading 40 MiB keeps the cache within its limit.
    let mut at = 10;
    while at < 40 * MIB as u64 {
        assert!(is_pattern(at, &read_exact(&mut resource, 100_000)));
        at += 100_000;
    }
    assert!(
        handle.stats().peak_cached_bytes <= 8 * MIB,
        "{:?}",
        handle.stats()
    );
    // Dropping the reader ends the job and the connection.
    drop(resource);
    drop(handle);
    wait_for("the connection closed", || server.live_connections() == 0);
}

/// The bytes that the network delivered, once the count stood still for
/// 300 ms (the job waits).
fn settled_received(handle: &MediaHandle) -> u64 {
    let mut last = handle.stats().received_bytes;
    let mut since = Instant::now();
    while since.elapsed() < Duration::from_millis(300) {
        thread::sleep(Duration::from_millis(10));
        let now = handle.stats().received_bytes;
        if now != last {
            last = now;
            since = Instant::now();
        }
    }
    last
}

/// M16 step 3a: the job of a live stream (no size, no ranges, no duration)
/// reads a window ahead of the reader and leaves the rest in the socket, as
/// Chromium does (the burst of a station, an element that does not play):
/// `STREAM_WINDOW_SECONDS` of media by the rate that the owner tells, at least
/// 32 KiB; the resource is idle while the window is full.
#[test]
fn a_live_stream_is_read_a_window_ahead_and_the_rate_sets_the_window() {
    let server = TestServer::start(vec![("/live", Route::new(Body::Endless))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/live")));
    let handle = resource.handle();
    // 96 kbit/s: 2.25 s are 27,000 bytes, so the least window of 32 KiB holds.
    handle.set_stream_rate(Some(12_000.0));
    assert!(is_pattern(0, &read_exact(&mut resource, 100)));
    wait_for("the window", || handle.stats().idle);
    let received = settled_received(&handle);
    assert!(
        (32 * 1024..=2 * 32 * 1024 + 100).contains(&received),
        "received {received}"
    );
    assert!(handle.stats().idle);
    // A higher rate makes a larger window: 256 kbit/s are 72,000 bytes.
    handle.set_stream_rate(Some(32_000.0));
    wait_for("the larger window", || {
        handle.stats().received_bytes > 72_000
    });
    let received = settled_received(&handle);
    assert!(
        (72_000..=72_000 + 32 * 1024 + 100).contains(&received),
        "received {received}"
    );
    // The reader that takes bytes lets the job read on: the cache stays a
    // window ahead of it, to the end of 2 MiB.
    let mut at = 100;
    while at < 2 * MIB as u64 {
        assert!(is_pattern(at, &read_exact(&mut resource, 50_000)));
        at += 50_000;
    }
    let received = settled_received(&handle);
    assert!(
        received >= at + 72_000 && received <= at + 72_000 + 32 * 1024,
        "received {received} at {at}"
    );
    assert!(handle.stats().idle);
}

/// The window has an upper bound (review of step 3a): a rate that a hostile
/// stream makes huge (one packet of a megabyte in half a second, or a bit rate
/// that its header claims) gives at most the read-ahead of a file, 15 MiB, and
/// a rate that is NaN, infinite, zero or negative gives the window of an
/// unknown rate.
#[test]
fn the_window_of_a_live_stream_has_an_upper_bound() {
    let server = TestServer::start(vec![("/live", Route::new(Body::Endless))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/live")));
    let handle = resource.handle();
    handle.set_stream_rate(Some(1e12));
    assert!(is_pattern(0, &read_exact(&mut resource, 100)));
    wait_for("the window", || handle.stats().idle);
    let received = settled_received(&handle);
    let cap = 15 * MIB as u64;
    assert!(
        (cap..=cap + 32 * 1024 + 100).contains(&received),
        "received {received}, the cap is {cap}"
    );
    assert!(handle.stats().idle);
}

/// A rate that is not a finite number above zero is the window of an unknown
/// rate (64 KiB, and a read of 32 KiB).
#[test]
fn a_rate_that_is_not_a_number_gives_the_unknown_window() {
    for (rate, most) in [
        (f64::NAN, 3 * 64 * 1024),
        (0.0, 3 * 64 * 1024),
        (-5.0, 3 * 64 * 1024),
        (f64::INFINITY, 3 * 64 * 1024),
    ] {
        let server = TestServer::start(vec![("/live", Route::new(Body::Endless))]);
        let loader = loader();
        let mut resource = loader.open_media(request(server.url("/live")));
        let handle = resource.handle();
        handle.set_stream_rate(Some(rate));
        assert!(is_pattern(0, &read_exact(&mut resource, 100)));
        wait_for("the window", || handle.stats().idle);
        let received = settled_received(&handle);
        assert!(received <= most, "rate {rate}: received {received}");
    }
}

/// A live stream that a duration is known for is no live stream: its job reads
/// ahead as the read-ahead says (the window is off), and a stream whose
/// duration the owner never tells stays within the window.
#[test]
fn a_duration_turns_the_window_of_a_stream_off() {
    let server = TestServer::start(vec![("/s", Route::new(Body::Endless))]);
    let loader = loader();
    let opts = options(32 * MIB, 4 * MIB, ReadAhead::Bytes(4 * MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/s")), opts);
    let handle = resource.handle();
    assert!(is_pattern(0, &read_exact(&mut resource, 10)));
    wait_for("the window", || handle.stats().idle);
    let held = settled_received(&handle);
    assert!(held <= 3 * 64 * 1024, "received {held}");
    handle.set_duration(Some(200.0));
    wait_for("the read-ahead", || {
        handle.stats().received_bytes >= 4 * MIB as u64
    });
}

/// The runs of bytes that the cache holds (`buffered` of an audio file).
#[test]
fn the_cached_ranges_are_the_runs_of_bytes_in_the_cache() {
    let server = TestServer::start(vec![("/v.mp3", Route::bytes(pattern(300_000)))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp3")));
    let handle = resource.handle();
    assert_eq!(resource.size(), Some(300_000));
    assert_eq!(read_to_end(&mut resource), pattern(300_000));
    assert_eq!(handle.cached_ranges(), vec![(0, 300_000)]);
}

#[test]
fn statuses_other_than_200_and_206_fail_the_resource() {
    let server = TestServer::start(vec![
        ("/404", Route::status(404)),
        ("/500", Route::status(500)),
        ("/empty", Route::bytes(Vec::new())),
    ]);
    let loader = loader();
    for (path, status) in [
        ("/404", 404),
        ("/500", 500),
        ("/empty", 416),
        ("/none", 404),
    ] {
        let mut resource = loader.open_media(request(server.url(path)));
        assert_eq!(resource.size(), None, "{path}");
        assert!(resource.read(&mut [0; 10]).is_err(), "{path}");
        assert!(resource.seek(0).is_err(), "{path}");
        let error = resource.handle().error().expect("an error");
        assert!(
            matches!(&*error, NetError::Status(s) if *s == status),
            "{path}: {error:?}"
        );
    }
}

#[test]
fn redirects_are_followed_and_later_ranges_go_to_the_final_url() {
    let server = TestServer::start(vec![
        ("/a", Route::redirect("/b")),
        ("/b", Route::redirect("/c.mp4")),
        ("/c.mp4", Route::new(Body::Pattern(16 * MIB as u64))),
    ]);
    let loader = loader();
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/a")), opts);
    assert_eq!(resource.size(), Some(16 * MIB as u64));
    assert!(is_pattern(0, &read_exact(&mut resource, 100)));
    resource.seek(10 * MIB as u64).unwrap();
    assert!(is_pattern(10 * MIB as u64, &read_exact(&mut resource, 100)));
    let log = ranges(&server);
    assert_eq!(
        log,
        [
            "/a bytes=0-",
            "/b bytes=0-",
            "/c.mp4 bytes=0-",
            &format!("/c.mp4 bytes={}-", 10 * MIB),
        ]
    );
}

/// M16 step 3b2 (works item 7): a station's "listen" URL that redirects (301 or
/// 302) to the stream on another origin: the element plays the stream, and the
/// request to the other origin has the same `Range: bytes=0-` (Chromium, probe
/// cases `redirect-30*-other`). The stream is a body without a length and
/// without ranges, as a station's.
#[test]
fn a_listen_url_that_redirects_to_a_stream_on_another_origin_plays_the_stream() {
    let station = TestServer::start(vec![(
        "/stream",
        Route::bytes(pattern(150_000))
            .without_ranges()
            .without_length(),
    )]);
    let listen = TestServer::start(vec![(
        "/listen",
        Route::redirect(station.url("/stream").as_str()),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(listen.url("/listen")));
    assert_eq!(resource.size(), None);
    assert_eq!(read_to_end(&mut resource), pattern(150_000));
    assert_eq!(ranges(&listen), ["/listen bytes=0-"]);
    assert_eq!(ranges(&station), ["/stream bytes=0-"]);
    assert!(!resource.handle().stats().seekable);
}

#[test]
fn a_body_that_closes_early_is_requested_again_where_it_stopped() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(MIB)).closing_after(300_000, 1),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(read_to_end(&mut resource), pattern(MIB));
    // 4 whole blocks arrived (262,144 bytes), the rest of the block did not.
    assert_eq!(ranges(&server), ["/v.mp4 bytes=0-", "/v.mp4 bytes=262144-"]);
}

#[test]
fn a_server_that_always_closes_early_fails_the_resource() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(MIB)).closing_after(100, 1000),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let start = Instant::now();
    // The 100 bytes of a request are readable while they are in the partial
    // block (a retry drops it: the reader may see all, some or none); then
    // the resource fails.
    let mut got = 0;
    loop {
        match resource.read(&mut [0; 10]) {
            Ok(0) => panic!("the resource ended"),
            Ok(n) => got += n,
            Err(_) => break,
        }
    }
    assert!(got <= 100, "{got}");
    assert!(start.elapsed() < Duration::from_secs(10));
    // The first request, two more, then it gives up.
    assert_eq!(server.requests().len(), 3);
    assert!(resource.handle().error().is_some());
}

#[test]
fn a_failed_resource_still_serves_its_cache() {
    // The first 200,000 bytes arrive, then the connection closes and the
    // next request gets a 500.
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(MIB))
            .closing_after(200_000, 1)
            .failing_after(1, 500),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    // Wait for the failure, so that the third block is in the cache and the
    // partial fourth one (a retry drops it) is gone: the bytes that the
    // reads below give do not depend on the timing of the network threads.
    let handle = resource.handle();
    wait_for("the request fails after three blocks", || {
        handle.error().is_some()
            && handle
                .cached_ranges()
                .first()
                .is_some_and(|&(start, end)| start == 0 && end >= 196_608)
    });
    // Blocks 0 to 2 (196,608 bytes) are cached; the next ones fail.
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let error = loop {
        match resource.read(&mut buf) {
            Ok(0) => panic!("the resource ended"),
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(error) => break error,
        }
    };
    assert_eq!(data, pattern(196_608));
    assert!(error.to_string().contains("500"), "{error}");
}

#[test]
fn cors_applies_to_the_request_of_the_element() {
    let origin = Url::parse("https://page.test/").unwrap().origin();
    let server = TestServer::start(vec![
        ("/plain.mp4", Route::bytes(pattern(5000))),
        (
            "/cors.mp4",
            Route::bytes(pattern(5000))
                .with_header("Access-Control-Allow-Origin", "https://page.test"),
        ),
    ]);
    let loader = loader();
    let cors = |path: &str| {
        let mut r = request(server.url(path)).with_initiator(Some(origin.clone()));
        r.mode = RequestMode::Cors;
        r.credentials = CredentialsMode::SameOrigin;
        r
    };
    // `crossorigin`: the check needs `Access-Control-Allow-Origin`.
    let mut denied = loader.open_media(cors("/plain.mp4"));
    assert_eq!(denied.size(), None);
    assert!(matches!(
        denied.handle().error().as_deref(),
        Some(NetError::Cors(_))
    ));
    let mut allowed = loader.open_media(cors("/cors.mp4"));
    assert_eq!(read_to_end(&mut allowed), pattern(5000));
    let sent = &server.requests();
    assert_eq!(
        sent.last()
            .unwrap()
            .headers
            .get("origin")
            .map(String::as_str),
        Some("https://page.test")
    );
    // Without the attribute the request is `no-cors`: an opaque response
    // plays.
    let plain = request(server.url("/plain.mp4")).with_initiator(Some(origin));
    let mut opaque = loader.open_media(plain);
    assert_eq!(read_to_end(&mut opaque), pattern(5000));
}

/// What a resource gives when its first body closes after 300,000 bytes
/// and the next response is refused: the 4 whole blocks of the first
/// response, and at most the rest of it (the bytes of the block that did
/// not complete are readable until the retry drops them). No byte of the
/// refused response, which is not the pattern.
fn assert_only_the_first_body(data: &[u8]) {
    assert!((262_144..=300_000).contains(&data.len()), "{}", data.len());
    assert!(is_pattern(0, data));
}

/// Reads `resource` to its end or its failure: the bytes and the error.
fn read_until_error(resource: &mut MediaResource) -> (Vec<u8>, Option<io::Error>) {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match resource.read(&mut buf) {
            Ok(0) => return (data, None),
            Ok(n) => data.extend_from_slice(&buf[..n]),
            Err(error) => return (data, Some(error)),
        }
    }
}

/// ADR 0181 section 1 (HTML "verify a media response"): each range request
/// has its own redirects. The first response is the page's own; the server
/// sends the next range to another origin. That response is opaque and has
/// another origin: it is refused, none of its bytes is readable, and the
/// resource is not readable by the page from then on.
#[test]
fn a_later_range_that_is_redirected_to_another_origin_is_refused() {
    let other = TestServer::start(vec![("/secret.mp4", Route::bytes(vec![0xEE; MIB]))]);
    let own = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(MIB))
            .closing_after(300_000, 1)
            .redirecting_after(1, other.url("/secret.mp4").as_str()),
    )]);
    let page = own.url("/").origin();
    let loader = loader();
    let mut resource =
        loader.open_media(request(own.url("/v.mp4")).with_initiator(Some(page.clone())));
    assert_eq!(resource.size(), Some(MIB as u64));
    let handle = resource.handle();
    assert_eq!(handle.cors_same_origin(), Some(true));
    let (data, error) = read_until_error(&mut resource);
    assert_only_the_first_body(&data);
    let error = error.expect("the resource fails").to_string();
    assert!(error.contains("another origin"), "{error}");
    assert_eq!(handle.cors_same_origin(), Some(false));
    assert_eq!(ranges(&own), ["/v.mp4 bytes=0-", "/v.mp4 bytes=262144-"]);
    assert_eq!(ranges(&other), ["/secret.mp4 bytes=262144-"]);
    // A new load of the page's own file starts clean.
    own.set("/w.mp4", Route::bytes(pattern(5000)));
    let mut again = loader.open_media(request(own.url("/w.mp4")).with_initiator(Some(page)));
    assert_eq!(read_to_end(&mut again), pattern(5000));
    assert_eq!(again.handle().cors_same_origin(), Some(true));
}

/// The reverse: the first response comes from another origin (a redirect of
/// the page's URL), a later range is redirected back to the page's origin.
/// The resource is not readable from its first response, and the later
/// response, which is opaque as its request is, is refused.
#[test]
fn an_opaque_resource_takes_no_later_range_of_the_pages_origin() {
    let own = TestServer::start(vec![("/own.mp4", Route::bytes(vec![0xEE; MIB]))]);
    let other = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(MIB))
            .closing_after(300_000, 1)
            .redirecting_after(1, own.url("/own.mp4").as_str()),
    )]);
    own.set("/start", Route::redirect(other.url("/v.mp4").as_str()));
    let page = own.url("/").origin();
    let loader = loader();
    let mut resource = loader.open_media(request(own.url("/start")).with_initiator(Some(page)));
    assert_eq!(resource.size(), Some(MIB as u64));
    let handle = resource.handle();
    assert_eq!(handle.cors_same_origin(), Some(false));
    let (data, error) = read_until_error(&mut resource);
    assert_only_the_first_body(&data);
    assert!(error.is_some());
    assert_eq!(handle.cors_same_origin(), Some(false));
    assert_eq!(ranges(&own), ["/start bytes=0-", "/own.mp4 bytes=262144-"]);
}

/// A resource of another origin without CORS plays (its later ranges have
/// the same origin) and is never readable; with `crossorigin` and responses
/// that pass the CORS check, ranges of several origins are one readable
/// resource.
#[test]
fn opaque_resources_play_unreadable_and_cors_responses_may_mix_origins() {
    let page = Url::parse("https://page.test/").unwrap().origin();
    let star = |route: Route| route.with_header("Access-Control-Allow-Origin", "*");
    let second = TestServer::start(vec![("/v.mp4", star(Route::bytes(pattern(MIB))))]);
    let first = TestServer::start(vec![
        (
            "/plain.mp4",
            Route::bytes(pattern(MIB)).closing_after(300_000, 1),
        ),
        (
            "/cors.mp4",
            star(Route::bytes(pattern(MIB)))
                .closing_after(300_000, 1)
                .redirecting_after(1, second.url("/v.mp4").as_str()),
        ),
    ]);
    let loader = loader();
    let plain = request(first.url("/plain.mp4")).with_initiator(Some(page.clone()));
    let mut opaque = loader.open_media(plain);
    assert_eq!(read_to_end(&mut opaque), pattern(MIB));
    assert_eq!(opaque.handle().cors_same_origin(), Some(false));
    let mut cors = request(first.url("/cors.mp4")).with_initiator(Some(page));
    cors.mode = RequestMode::Cors;
    cors.credentials = CredentialsMode::SameOrigin;
    let mut mixed = loader.open_media(cors);
    assert_eq!(read_to_end(&mut mixed), pattern(MIB));
    assert_eq!(mixed.handle().cors_same_origin(), Some(true));
    assert_eq!(ranges(&second), ["/v.mp4 bytes=262144-"]);
}

#[test]
fn file_urls_read_directly_and_seek() {
    let dir = TempDir::new();
    let path = dir.path().join("a.mp4");
    fs::write(&path, pattern(100_000)).unwrap();
    let loader = loader();
    let mut resource = loader.open_media(request(Url::from_file_path(&path).unwrap()));
    assert_eq!(resource.size(), Some(100_000));
    assert_eq!(resource.handle().cors_same_origin(), None);
    assert_eq!(read_exact(&mut resource, 10), pattern(10));
    resource.seek(99_990).unwrap();
    assert_eq!(read_to_end(&mut resource), pattern(100_000)[99_990..]);
    let missing = dir.path().join("none.mp4");
    let mut gone = loader.open_media(request(Url::from_file_path(&missing).unwrap()));
    assert!(gone.read(&mut [0; 4]).is_err());
    assert!(matches!(
        gone.handle().error().as_deref(),
        Some(NetError::Status(404))
    ));
    let mut folder = loader.open_media(request(Url::from_directory_path(dir.path()).unwrap()));
    assert!(folder.read(&mut [0; 4]).is_err());
    assert!(folder.handle().error().is_some());
    // Cancel works for a file, too.
    resource.cancel();
    assert!(resource.read(&mut [0; 4]).is_err());
}

#[test]
fn data_and_memory_resources_are_in_memory() {
    let loader = loader();
    let url = Url::parse("data:video/mp4;base64,AAECAwQFBgcICQ==").unwrap();
    let mut resource = loader.open_media(request(url));
    assert_eq!(resource.size(), Some(10));
    assert_eq!(read_exact(&mut resource, 3), [0, 1, 2]);
    resource.seek(8).unwrap();
    assert_eq!(read_to_end(&mut resource), [8, 9]);
    // No requests: the owner decides by the URL whether the page may read.
    assert_eq!(resource.handle().cors_same_origin(), None);
    let mut blob = MediaResource::from_bytes(vec![7u8; 5]);
    assert_eq!(blob.size(), Some(5));
    assert_eq!(read_to_end(&mut blob), [7; 5]);
    let mut bad = loader.open_media(request(Url::parse("data:nocomma").unwrap()));
    assert!(bad.read(&mut [0; 4]).is_err());
    let mut other = loader.open_media(request(Url::parse("ftp://a.test/x").unwrap()));
    assert!(other.read(&mut [0; 4]).is_err());
}

#[test]
fn resume_reads_the_cache_again_after_a_cancel() {
    let server = TestServer::start(vec![("/v.mp4", Route::new(Body::Pattern(32 * MIB as u64)))]);
    let loader = loader();
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    let handle = resource.handle();
    assert!(is_pattern(0, &read_exact(&mut resource, 1000)));
    handle.cancel();
    assert!(resource.read(&mut [0; 10]).is_err());
    handle.resume();
    let mut again = handle.reader();
    assert!(is_pattern(0, &read_exact(&mut again, 1000)));
    // Past the cache a new request opens.
    again.seek(20 * MIB as u64).unwrap();
    assert!(is_pattern(20 * MIB as u64, &read_exact(&mut again, 1000)));
}

#[test]
fn several_resources_share_the_page_budget() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::new(Body::Pattern(200 * MIB as u64)),
    )]);
    let loader = loader();
    let budget = Arc::clone(loader.media_budget());
    let opts = options(64 * MIB, 8 * MIB, ReadAhead::Bytes(8 * MIB as u64));
    let mut resources: Vec<MediaResource> = (0..8)
        .map(|_| loader.open_media_with(request(server.url("/v.mp4")), opts))
        .collect();
    for resource in &mut resources {
        assert!(is_pattern(0, &read_exact(resource, 10)));
    }
    wait_for("the caches fill", || budget.used() >= 8 * 8 * MIB);
    assert!(budget.used() <= budget.limit());
    drop(resources);
    wait_for("the budget is free", || budget.used() == 0);
}

#[test]
fn the_page_budget_stalls_a_resource_that_cannot_reserve() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::new(Body::Pattern(200 * MIB as u64)),
    )]);
    let loader = loader();
    // Take all but 2 MiB of the page budget.
    let hold = crate::budget::Reservation::new(loader.media_budget(), PAGE_BUDGET_BYTES - 2 * MIB)
        .expect("fits");
    let opts = options(64 * MIB, 8 * MIB, ReadAhead::Bytes(16 * MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    let handle = resource.handle();
    assert!(is_pattern(0, &read_exact(&mut resource, 10)));
    wait_for("stalled", || handle.stats().stalled);
    assert!(handle.stats().cached_bytes <= 2 * MIB);
    // The reader still gets its data: the job waits for room, which reading
    // ahead of the window frees.
    let mut at = 10u64;
    while at < 6 * MIB as u64 {
        assert!(is_pattern(at, &read_exact(&mut resource, 65_536)));
        at += 65_536;
    }
    drop(hold);
    wait_for("room again", || !handle.stats().stalled);
}

/// A fixture directory with one recorded media response; the body file is
/// `body` (copied or linked by the caller into `files/`).
fn fixture_with(dir: &Path, url: &str, body_name: &str) {
    fs::create_dir_all(dir.join("files")).unwrap();
    let manifest = format!(
        r#"{{"version": 1, "entries": [{{"method": "GET", "url": "{url}", "status": 200,
        "headers": [["content-type", "video/mp4"]], "body": "files/{body_name}"}}]}}"#
    );
    fs::write(dir.join("manifest.json"), manifest).unwrap();
}

#[test]
fn replay_answers_range_requests_from_a_whole_recording() {
    let dir = TempDir::new();
    fixture_with(dir.path(), "https://media.test/v.mp4", "v.mp4");
    fs::write(dir.path().join("files/v.mp4"), pattern(10_000)).unwrap();
    let replay = ReplayFetcher::load(dir.path()).unwrap();
    let url = Url::parse("https://media.test/v.mp4").unwrap();
    let ask = |range: Option<&str>| {
        let mut r = request(url.clone());
        if let Some(range) = range {
            r.headers.append("range", range);
        }
        replay.fetch(&r).unwrap()
    };
    let whole = ask(None);
    assert_eq!((whole.status, whole.body.len()), (200, 10_000));
    assert!(!whole.headers.contains("content-range"));
    let part = ask(Some("bytes=100-199"));
    assert_eq!(part.status, 206);
    assert_eq!(
        part.headers.get("content-range"),
        Some("bytes 100-199/10000")
    );
    assert_eq!(part.headers.get("accept-ranges"), Some("bytes"));
    assert_eq!(part.body, pattern(10_000)[100..200]);
    let open = ask(Some("bytes=9990-"));
    assert_eq!(
        open.headers.get("content-range"),
        Some("bytes 9990-9999/10000")
    );
    assert_eq!(open.body.len(), 10);
    let suffix = ask(Some("bytes=-5"));
    assert_eq!(suffix.body, pattern(10_000)[9995..]);
    let outside = ask(Some("bytes=10000-"));
    assert_eq!(outside.status, 416);
    assert_eq!(outside.headers.get("content-range"), Some("bytes */10000"));
    assert_eq!(outside.body.len(), 0);
    // A range that is not valid or not a single one is ignored: 200.
    for range in ["bytes=5-2", "bytes=0-1,5-6", "items=0-1"] {
        assert_eq!(ask(Some(range)).status, 200, "{range}");
    }
    // The stream is the same as the buffered body.
    let mut r = request(url);
    r.headers.append("range", "bytes=10-19");
    let streamed = replay.fetch_stream(&r).unwrap();
    assert_eq!(streamed.head.status, 206);
    assert_eq!(streamed.head.body.len(), 0);
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut { streamed.body }, &mut bytes).unwrap();
    assert_eq!(bytes, pattern(10_000)[10..20]);
}

#[test]
fn a_large_replay_body_is_read_at_an_offset_not_loaded() {
    let dir = TempDir::new();
    fixture_with(dir.path(), "https://media.test/big.mp4", "big.mp4");
    // Over the limit for bodies that stay in memory.
    let big = pattern(9 * MIB);
    fs::write(dir.path().join("files/big.mp4"), &big).unwrap();
    let replay = ReplayFetcher::load(dir.path()).unwrap();
    let loader = loader_for(Arc::new(replay));
    let url = Url::parse("https://media.test/big.mp4").unwrap();
    let opts = options(4 * MIB, MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(url), opts);
    assert_eq!(resource.size(), Some(9 * MIB as u64));
    assert_eq!(read_exact(&mut resource, 100), big[..100]);
    resource.seek(8 * MIB as u64 + 7).unwrap();
    assert_eq!(read_to_end(&mut resource), big[8 * MIB + 7..]);
    assert!(resource.handle().stats().peak_cached_bytes <= 4 * MIB);
}

/// The 4K test file (161 MB), when the checkout has it (`fixtures/js` is a
/// link to the main checkout's files).
fn real_file() -> Option<std::path::PathBuf> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/js/media/mux-highest.mp4");
    path.exists().then_some(path)
}

/// Reads `resource` to its end and compares it with `path`; returns the
/// number of bytes.
fn compare_with_file(resource: &mut MediaResource, path: &Path) -> u64 {
    let mut file = File::open(path).unwrap();
    let mut total = 0u64;
    let mut mine = vec![0u8; MIB];
    let mut theirs = vec![0u8; MIB];
    loop {
        let n = resource.read(&mut mine).unwrap();
        if n == 0 {
            return total;
        }
        io::Read::read_exact(&mut file, &mut theirs[..n]).unwrap();
        assert!(mine[..n] == theirs[..n], "the bytes differ at {total}");
        total += n as u64;
    }
}

#[test]
fn the_4k_file_is_never_held_whole_over_the_local_server() {
    let Some(path) = real_file() else {
        eprintln!("skipped: fixtures/js/media/mux-highest.mp4 is not there");
        return;
    };
    let server = TestServer::start(vec![("/v.mp4", Route::file(&path))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    let size = resource.size().unwrap();
    assert_eq!(size, fs::metadata(&path).unwrap().len());
    handle.set_duration(Some(35.968));
    handle.set_read_ahead(ReadAhead::AUTO);
    assert_eq!(compare_with_file(&mut resource, &path), size);
    let stats = handle.stats();
    eprintln!("4K over the server: {stats:?}");
    assert!(stats.peak_cached_bytes <= ELEMENT_CACHE_BYTES, "{stats:?}");
    assert!(loader.media_budget().used() <= ELEMENT_CACHE_BYTES);
}

#[test]
fn the_4k_file_is_never_held_whole_through_the_replay() {
    let Some(path) = real_file() else {
        eprintln!("skipped: fixtures/js/media/mux-highest.mp4 is not there");
        return;
    };
    let dir = TempDir::new();
    fixture_with(dir.path(), "https://media.test/4k.mp4", "4k.mp4");
    // A link, not a copy.
    symlink(
        fs::canonicalize(&path).unwrap(),
        dir.path().join("files/4k.mp4"),
    )
    .unwrap();
    let replay = ReplayFetcher::load(dir.path()).unwrap();
    let loader = loader_for(Arc::new(replay));
    let url = Url::parse("https://media.test/4k.mp4").unwrap();
    let mut resource = loader.open_media(request(url));
    let handle = resource.handle();
    handle.set_duration(Some(35.968));
    let size = resource.size().unwrap();
    assert_eq!(compare_with_file(&mut resource, &path), size);
    let stats = handle.stats();
    eprintln!("4K through the replay: {stats:?}");
    assert!(stats.peak_cached_bytes <= ELEMENT_CACHE_BYTES, "{stats:?}");
    // A seek to 60 %: one request at the block of the target.
    let target = size * 6 / 10;
    resource.seek(target).unwrap();
    let buf = [0u8; 100];
    let mut file = File::open(&path).unwrap();
    io::Seek::seek(&mut file, io::SeekFrom::Start(target)).unwrap();
    let mut expected = [0u8; 100];
    io::Read::read_exact(&mut file, &mut expected).unwrap();
    assert_eq!(read_exact(&mut resource, buf.len()), expected);
}

// ---- Fix round of the review of feature 4 ----

/// Runs `f` on a thread and returns its result, or `None` when it does not
/// end within `limit` (the thread stays blocked: a failing test only).
fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}

#[test]
fn resume_after_a_cancel_while_opening_opens_the_resource_again() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(1000)).holding_headers(Duration::from_millis(300)),
    )]);
    let loader = loader();
    let resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    wait_for("the request arrived", || !server.requests().is_empty());
    thread::sleep(Duration::from_millis(50));
    handle.cancel();
    // The first request ends (the server answers) and finds itself stale.
    wait_for("the first request ended", || server.live_connections() == 0);
    handle.resume();
    let mut reader = handle.reader();
    let read = within(Duration::from_secs(10), move || {
        let mut buf = [0u8; 10];
        reader.read(&mut buf).map(|n| (n, buf))
    })
    .expect("the read must not block forever");
    let (n, buf) = read.unwrap();
    assert!(n > 0 && is_pattern(0, &buf[..n]));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn dropping_the_last_owner_frees_the_cache_while_a_job_waits_in_the_network() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::new(Body::Pattern(64 * MIB as u64)).stalling_after(3 * MIB as u64),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    read_exact(&mut resource, 10);
    // 48 complete blocks and the empty partial block after them.
    wait_for("cached", || handle.stats().cached_bytes >= 3 * MIB + BLOCK);
    let budget = Arc::clone(loader.media_budget());
    assert!(budget.used() >= 3 * MIB);
    // A cancel keeps the cache for a resume.
    handle.cancel();
    assert!(budget.used() >= 3 * MIB);
    drop(resource);
    drop(handle);
    // The job thread still waits for the stalled server (it holds the
    // cache), but the budget has its bytes back.
    assert_eq!(budget.used(), 0);
    assert_eq!(server.live_connections(), 1);
}

#[test]
fn a_stream_that_idles_longer_than_the_request_limit_reads_on() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(3_000_000)).without_ranges(),
    )]);
    // A request limit of 400 ms; the reader pauses for 1.5 s.
    let fetcher = Arc::new(NetworkFetcher::without_proxy_with_timeout(
        Duration::from_millis(400),
    ));
    let loader = loader_for(fetcher);
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    assert!(is_pattern(0, &read_exact(&mut resource, 10)));
    thread::sleep(Duration::from_millis(1500));
    let rest = read_to_end(&mut resource);
    assert_eq!(rest.len(), 3_000_000 - 10);
    assert!(is_pattern(10, &rest));
    assert!(resource.handle().error().is_none());
}

#[test]
fn the_body_of_a_later_range_has_the_request_limit_but_a_body_from_the_start_has_none() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(100_000)).stalling_after(1000),
    )]);
    let fetcher = NetworkFetcher::without_proxy_with_timeout(Duration::from_millis(300));
    let open = |range: &str| {
        let mut r = request(server.url("/v.mp4"));
        r.headers.set("range", range);
        let mut body = fetcher.fetch_stream(&r).unwrap().body;
        let mut first = [0u8; 1000];
        io::Read::read_exact(&mut body, &mut first).unwrap();
        body
    };
    // A later range: the body ends with an error after the limit.
    let mut later = open("bytes=10-");
    let ended = within(Duration::from_secs(10), move || {
        io::Read::read(&mut later, &mut [0u8; 10])
    })
    .expect("the limit ends the read");
    assert!(ended.is_err(), "{ended:?}");
    // From the start: the read still waits after the limit.
    let mut start = open("bytes=0-");
    let waiting = within(Duration::from_millis(1200), move || {
        io::Read::read(&mut start, &mut [0u8; 10])
    });
    assert!(waiting.is_none(), "{waiting:?}");
}

/// A seekable resource over a lying server: opens, reads the start, then a
/// far seek reopens and meets the lie.
fn lying_server_fails_the_reopen(lie: Lie) {
    let server = TestServer::start(vec![("/v.mp4", Route::bytes(pattern(3 * MIB)).lying(lie))]);
    let loader = loader();
    let opts = options(8 * MIB, 2 * MIB, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/v.mp4")), opts);
    let handle = resource.handle();
    assert!(is_pattern(0, &read_exact(&mut resource, 1000)));
    wait_for("the first block range is cached", || {
        handle.stats().cached_bytes >= MIB
    });
    resource.seek(5 * MIB as u64 / 2).unwrap();
    let error = resource.read(&mut [0; 10]).unwrap_err();
    assert!(
        error.to_string().contains("range") || error.to_string().contains("Range"),
        "{error}"
    );
    assert!(
        matches!(handle.error().as_deref(), Some(NetError::Range(_))),
        "{:?}",
        handle.error()
    );
    // The blocks that were read stay readable, through another reader.
    let mut again = handle.reader();
    assert!(is_pattern(0, &read_exact(&mut again, 1000)));
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_206_that_starts_at_another_byte_than_requested_fails_the_resource() {
    lying_server_fails_the_reopen(Lie::ShiftedStart);
}

#[test]
fn a_total_that_changes_between_responses_fails_the_resource() {
    lying_server_fails_the_reopen(Lie::ChangingTotal);
}

#[test]
fn a_200_to_a_request_for_a_later_range_fails_the_resource() {
    lying_server_fails_the_reopen(Lie::WholeForLaterRanges);
}

#[test]
fn a_resource_below_the_floor_progresses_while_others_hold_the_page_budget() {
    let server = TestServer::start(vec![
        ("/big.mp4", Route::new(Body::Pattern(200 * MIB as u64))),
        ("/small.mp4", Route::new(Body::Pattern(5 * MIB as u64))),
    ]);
    let fetcher: Arc<dyn Fetcher> = Arc::new(NetworkFetcher::without_proxy());
    let pool = MediaPool::new();
    let budget = ByteBudget::new(4 * MIB);
    let opts = options(64 * MIB, 0, ReadAhead::Bytes(16 * MIB as u64));
    let open_one = |path: &str| open(request(server.url(path)), &fetcher, &pool, &budget, opts);
    let mut first = open_one("/big.mp4");
    let mut second = open_one("/big.mp4");
    read_exact(&mut first, 10);
    read_exact(&mut second, 10);
    wait_for("the budget is full", || budget.used() >= 4 * MIB);
    // Both big resources have their cache and wait: nothing is left.
    let mut third = open_one("/small.mp4");
    let read = within(Duration::from_secs(20), move || {
        let data = read_to_end(&mut third);
        (data.len(), is_pattern(0, &data))
    })
    .expect("a resource below the floor must progress");
    assert_eq!(read, (5 * MIB, true));
    drop((first, second));
    wait_for("the budget is free", || budget.used() == 0);
}

#[test]
fn a_retry_gives_back_the_block_that_did_not_complete() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(300_000)).closing_after(100_000, 1),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    assert_eq!(read_to_end(&mut resource), pattern(300_000));
    assert_eq!(server.requests().len(), 2);
    wait_for("reserved equals the cached bytes", || {
        handle.stats().cached_bytes == 300_000
    });
}

/// M16 step 2c: the connection of a stream fails (a body that ends before
/// its `Content-Length`): the bytes that arrived are read, then the reader
/// waits (Chromium: `waiting`, no `error`) until the load is cancelled.
#[test]
fn a_lost_connection_of_a_stream_is_a_wait_that_a_cancel_ends() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::bytes(pattern(300_000))
            .without_ranges()
            .closing_after(100_000, 1),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        let mut buf = vec![0u8; 40_000];
        let error = loop {
            match resource.read(&mut buf) {
                Ok(0) => panic!("the stream ended at {}", data.len()),
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(error) => break error,
            }
        };
        (data, error)
    });
    // All 100,000 bytes are readable (one complete block, one partial).
    wait_for("the connection is lost", || handle.stats().connection_lost);
    thread::sleep(Duration::from_millis(1200));
    assert!(!reader.is_finished(), "the read must wait, not end");
    let stats = handle.stats();
    assert!(stats.connection_lost && !stats.idle, "{stats:?}");
    assert!(handle.error().is_none());
    assert_eq!(server.requests().len(), 1, "a stream does not reconnect");
    handle.cancel();
    wait_for("the cancel ends the wait", || reader.is_finished());
    let (data, error) = reader.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    assert_eq!(data, pattern(100_000));
    // The partial block was dropped with the job: only the complete block
    // is held.
    assert_eq!(handle.stats().cached_bytes, 65_536);
}

/// M16 step 3b1 (works item 4): a body without a length that ends with a TCP
/// reset (`SO_LINGER` 0) is a lost connection, a wait that a cancel ends:
/// `ureq` takes the reset for the end of the body, so before this step the
/// byte source saw the end (the element fired `ended`). The orderly close of
/// such a body is the end (`the_end_of_a_body_inside_a_block_ends_the_resource_there`,
/// route 0).
#[test]
fn a_reset_of_a_body_without_a_length_is_a_wait_not_the_end() {
    let server = TestServer::start(vec![(
        "/s.mp3",
        Route::bytes(pattern(100_000))
            .without_ranges()
            .without_length()
            .resetting(),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/s.mp3")));
    let handle = resource.handle();
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        let mut buf = vec![0u8; 40_000];
        let error = loop {
            match resource.read(&mut buf) {
                Ok(0) => panic!("the stream ended at {}", data.len()),
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(error) => break error,
            }
        };
        (data, error)
    });
    wait_for("the connection is lost", || handle.stats().connection_lost);
    thread::sleep(Duration::from_millis(500));
    assert!(!reader.is_finished(), "the read must wait, not end");
    let stats = handle.stats();
    assert!(stats.connection_lost && !stats.idle, "{stats:?}");
    assert!(handle.error().is_none());
    assert_eq!(server.requests().len(), 1, "a stream does not reconnect");
    handle.cancel();
    wait_for("the cancel ends the wait", || reader.is_finished());
    let (data, error) = reader.join().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    // The bytes that arrived before the reset are readable (a reset may
    // drop what the kernel had not delivered; none is wrong or repeated).
    assert!(!data.is_empty() && is_pattern(0, &data));
}

/// M16 step 2c, fix round: a lost stream connection ends its job and frees
/// its thread and place in the pool. 17 streams that reset (more than the
/// pool's 16 places) do not starve an 18th resource.
#[test]
fn lost_stream_connections_do_not_hold_pool_places() {
    let loader = loader();
    let mut servers = Vec::new();
    let mut resources = Vec::new();
    for _ in 0..17 {
        let server = TestServer::start(vec![(
            "/v.mp4",
            Route::bytes(pattern(300_000))
                .without_ranges()
                .closing_after(1_000, 1),
        )]);
        let mut resource = loader.open_media(request(server.url("/v.mp4")));
        let handle = resource.handle();
        assert_eq!(read_exact(&mut resource, 1_000), pattern(1_000));
        wait_for("the connection is lost", || handle.stats().connection_lost);
        let stats = handle.stats();
        assert!(!stats.idle, "{stats:?}");
        assert!(handle.error().is_none());
        servers.push(server);
        resources.push((resource, handle));
    }
    // The 18th gets its bytes in time.
    let server = TestServer::start(vec![("/ok.mp4", Route::bytes(pattern(200_000)))]);
    let mut resource = loader.open_media(request(server.url("/ok.mp4")));
    let read = within(Duration::from_secs(10), move || {
        let data = read_to_end(&mut resource);
        (data, resource)
    });
    let (data, _resource) = read.expect("the 18th resource waited for a place");
    assert_eq!(data, pattern(200_000));
    // The lost streams still wait (no end, no error) until their cancel.
    for (_, handle) in &resources {
        assert!(handle.stats().connection_lost && handle.error().is_none());
        handle.cancel();
    }
}

/// A clean close of a body without `Content-Length` is the end of the
/// stream, also inside a block; a `Content-Length` body and a seekable body
/// end where they end, too (M16 step 2c).
#[test]
fn the_end_of_a_body_inside_a_block_ends_the_resource_there() {
    let length = 100_000;
    let pace = Duration::from_millis(30);
    let routes = [
        Route::bytes(pattern(length))
            .without_ranges()
            .without_length(),
        Route::bytes(pattern(length)).without_ranges(),
        Route::bytes(pattern(length)),
    ];
    for (i, route) in routes.into_iter().enumerate() {
        let server = TestServer::start(vec![("/v.mp4", route.paced(pace))]);
        let loader = loader();
        let mut resource = loader.open_media(request(server.url("/v.mp4")));
        let handle = resource.handle();
        assert_eq!(read_to_end(&mut resource), pattern(length), "route {i}");
        assert_eq!(resource.read(&mut [0; 10]).unwrap(), 0);
        assert!(!handle.stats().connection_lost, "route {i}");
        assert!(handle.error().is_none(), "route {i}");
        wait_for("the job ends", || handle.stats().idle);
        assert_eq!(handle.stats().cached_bytes, length, "route {i}");
    }
}

/// M16 step 2c: a read at the live edge returns the bytes that have
/// arrived; it does not wait for a whole 64 KiB block.
#[test]
fn a_stream_gives_its_bytes_before_the_block_is_full() {
    let length = 6 * 16 * 1024;
    let server = TestServer::start(vec![(
        "/live.mp3",
        Route::bytes(pattern(length))
            .without_ranges()
            // The pace is long, so that the asserts on the bytes that the
            // server has sent do not depend on the scheduling of the test.
            .paced(Duration::from_secs(1)),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/live.mp3")));
    let handle = resource.handle();
    // The first read returns the first part (16 KiB), when the server has
    // sent less than a block.
    let mut buf = vec![0u8; BLOCK];
    let n = resource.read(&mut buf).unwrap();
    assert!(n > 0 && n < BLOCK, "{n}");
    assert!(
        server.bytes_sent() < BLOCK as u64,
        "{}",
        server.bytes_sent()
    );
    let mut data = buf[..n].to_vec();
    // Each later read waits for the next part only: its bytes are there
    // before the block is complete.
    while data.len() < 3 * 16 * 1024 {
        let n = resource.read(&mut buf).unwrap();
        assert!(n > 0, "the stream ended at {}", data.len());
        data.extend_from_slice(&buf[..n]);
    }
    // A reader that waits for whole blocks gets these 48 KiB only after
    // the fourth part (64 KiB) was sent.
    assert!(
        server.bytes_sent() < BLOCK as u64,
        "{}",
        server.bytes_sent()
    );
    assert_eq!(data, pattern(3 * 16 * 1024));
    handle.cancel();
}

/// M16 step 2c: a seekable resource with a slow body reads partial blocks;
/// a seek out of the block and back never serves the dropped partial block
/// as a complete one.
#[test]
fn a_seek_out_of_a_partial_block_and_back_refetches_the_block() {
    let length = 4 * MIB;
    let server = TestServer::start(vec![(
        "/v.mp4",
        // The pace is long, so that the asserts on the bytes that the
        // server has sent do not depend on the scheduling of the test.
        Route::bytes(pattern(length)).paced(Duration::from_secs(1)),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    assert_eq!(resource.size(), Some(length as u64));
    // A partial read: 16 KiB (less than a block) are in.
    let first = read_exact(&mut resource, 100);
    assert!(is_pattern(0, &first));
    assert!(server.bytes_sent() < BLOCK as u64);
    // A far seek replaces the job: the partial block 0 is dropped.
    let far = 3 * MIB as u64 + 7;
    resource.seek(far).unwrap();
    assert!(is_pattern(far, &read_exact(&mut resource, 1000)));
    // Back: block 0 must be fetched again (a dropped partial block that
    // served as a complete one would end the resource at its 16 KiB).
    resource.seek(0).unwrap();
    let back = read_exact(&mut resource, 20_000);
    assert_eq!(back, pattern(20_000));
    let log = ranges(&server);
    assert_eq!(log[0], "/v.mp4 bytes=0-");
    assert_eq!(log[1], format!("/v.mp4 bytes={}-", 3 * MIB));
    assert_eq!(log[2], "/v.mp4 bytes=0-", "{log:?}");
}

/// M16 step 2c: blocks are evicted while the next one is filled; the block
/// that is filled is never evicted and the data stays right.
#[test]
fn eviction_while_a_block_is_filled_keeps_the_data_and_the_limit() {
    let length = 2 * MIB;
    let server = TestServer::start(vec![(
        "/live.mp3",
        Route::bytes(pattern(length))
            .without_ranges()
            .paced(Duration::from_millis(2)),
    )]);
    let loader = loader();
    let opts = options(4 * BLOCK, BLOCK, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/live.mp3")), opts);
    let handle = resource.handle();
    let mut data = Vec::new();
    let mut buf = vec![0u8; 5_000];
    loop {
        match resource.read(&mut buf).unwrap() {
            0 => break,
            n => data.extend_from_slice(&buf[..n]),
        }
    }
    assert!(data == pattern(length), "the data of the stream is wrong");
    let stats = handle.stats();
    assert!(stats.peak_cached_bytes <= 4 * BLOCK, "{stats:?}");
}

/// M16 step 3b1: a stream whose cache evicted its oldest blocks (a cap of 4
/// blocks here, 64 MiB in the browser) tells where its cache starts, and a new
/// reader (the demuxer opened again for a seek) starts there, not at the
/// missing byte 0 where it would wait for ever. A seekable resource and a
/// stream that kept its start begin at 0.
#[test]
fn a_new_reader_of_a_stream_starts_at_the_first_cached_byte() {
    let length = 2 * MIB;
    let server = TestServer::start(vec![
        (
            "/live.mp3",
            Route::bytes(pattern(length))
                .without_ranges()
                .paced(Duration::from_millis(2)),
        ),
        ("/file.mp4", Route::bytes(pattern(length))),
    ]);
    let loader = loader();
    let opts = options(4 * BLOCK, BLOCK, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/live.mp3")), opts);
    let handle = resource.handle();
    // Nothing is evicted at the start.
    assert_eq!(read_exact(&mut resource, 100_000), pattern(100_000));
    assert_eq!(handle.stats().cache_start, 0);
    assert_eq!(handle.reader().start_offset(), 0);
    // Read on until the cap evicted the first blocks.
    let at = 1_500_000;
    let mut rest = read_exact(&mut resource, at - 100_000);
    assert_eq!(rest.len(), at - 100_000);
    rest.clear();
    let start = handle.stats().cache_start;
    assert!(
        start > 0 && start.is_multiple_of(BLOCK_U64),
        "start {start}"
    );
    // The cache keeps the newest blocks (at most 4) up to the reader's
    // position and the blocks that were read ahead.
    assert!(
        start + 4 * BLOCK_U64 >= at as u64 - BLOCK_U64,
        "start {start}"
    );
    // A reader made now starts there and reads the stream from that byte.
    let mut again = handle.reader();
    assert_eq!(again.start_offset(), start);
    let got = read_exact(&mut again, 10_000);
    assert!(is_pattern(start, &got));
    // A seekable resource always starts at 0.
    let mut file = loader.open_media_with(
        request(server.url("/file.mp4")),
        options(4 * BLOCK, BLOCK, ReadAhead::Bytes(MIB as u64)),
    );
    let file_handle = file.handle();
    read_exact(&mut file, length);
    assert_eq!(file_handle.stats().cache_start, 0);
    assert_eq!(file_handle.reader().start_offset(), 0);
}

/// M16 step 3b1 fix: between `reader()` and the first read of the new reader
/// the job may add blocks to a cache at its cap. The block at the new reader's
/// start must not be evicted by the old reader's position (a stream cannot
/// fetch it again: the first read would wait for ever). The test makes the
/// job's reservations itself, under the lock, so that nothing depends on the
/// timing of the job thread.
#[test]
fn the_first_block_of_a_new_stream_reader_is_not_evicted_before_its_first_read() {
    let length = 2 * MIB;
    let server = TestServer::start(vec![(
        "/live.mp3",
        Route::bytes(pattern(length))
            .without_ranges()
            .paced(Duration::from_millis(2)),
    )]);
    let loader = loader();
    let opts = options(6 * BLOCK, BLOCK, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/live.mp3")), opts);
    let handle = resource.handle();
    let at = 1_500_000;
    assert_eq!(read_exact(&mut resource, at).len(), at);
    let start = handle.stats().cache_start;
    // The cache starts farther behind the old reader than it keeps.
    assert!(
        start + 2 * BLOCK_U64 <= at as u64 - at as u64 % BLOCK_U64,
        "start {start}"
    );
    let mut again = handle.reader();
    assert_eq!(again.start_offset(), start);
    {
        let Kind::Net(inner) = &handle.control.kind else {
            panic!("a network resource");
        };
        let mut st = inner.lock();
        assert_eq!(st.pos, start);
        // The job's reservations at the cap, as many as the cache holds.
        let read_block = st.pos / BLOCK_U64;
        let mut taken = 0;
        while st.cache.reserve(read_block, BLOCK) {
            taken += 1;
            assert!(taken < 64, "the cache has no limit");
        }
        for _ in 0..taken {
            st.cache.unreserve(BLOCK);
        }
        assert!(
            st.cache.contains(start / BLOCK_U64),
            "the start was evicted"
        );
    }
    let got = read_exact(&mut again, 10_000);
    assert!(is_pattern(start, &got));
}

#[test]
fn a_cancelled_job_gives_back_its_partial_block_at_once() {
    let server = TestServer::start(vec![(
        "/v.mp4",
        Route::new(Body::Pattern(64 * MIB as u64)).stalling_after(100_000),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/v.mp4")));
    let handle = resource.handle();
    read_exact(&mut resource, 10);
    // One complete block, and the job waits inside the second.
    wait_for("the second block is reserved", || {
        handle.stats().cached_bytes == 2 * 65_536
    });
    // The bytes of the partial block are readable.
    assert_eq!(read_exact(&mut resource, 99_990).len(), 99_990);
    handle.cancel();
    // The partial block goes with the cancel, though the stale job still
    // waits for the server.
    assert_eq!(handle.stats().cached_bytes, 65_536);
    drop(server);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(handle.stats().cached_bytes, 65_536);
}

#[test]
fn replay_drops_the_stored_length_and_range_headers_of_a_partial_answer() {
    let dir = TempDir::new();
    fs::create_dir_all(dir.path().join("files")).unwrap();
    fs::write(dir.path().join("files/v.mp4"), pattern(10_000)).unwrap();
    let manifest = r#"{"version": 1, "entries": [{"method": "GET",
        "url": "https://media.test/v.mp4", "status": 200,
        "headers": [["content-type", "video/mp4"], ["content-length", "10000"],
                    ["accept-ranges", "none"], ["content-range", "bytes 0-1/2"]],
        "body": "files/v.mp4"}]}"#;
    fs::write(dir.path().join("manifest.json"), manifest).unwrap();
    let replay = ReplayFetcher::load(dir.path()).unwrap();
    let url = Url::parse("https://media.test/v.mp4").unwrap();
    let ask = |range: &str| {
        let mut r = request(url.clone());
        r.headers.append("range", range);
        replay.fetch(&r).unwrap()
    };
    let part = ask("bytes=100-199");
    assert_eq!(part.status, 206);
    assert!(!part.headers.contains("content-length"));
    assert_eq!(part.headers.get_all("accept-ranges").count(), 1);
    assert_eq!(part.headers.get("accept-ranges"), Some("bytes"));
    assert_eq!(part.headers.get_all("content-range").count(), 1);
    assert_eq!(
        part.headers.get("content-range"),
        Some("bytes 100-199/10000")
    );
    let outside = ask("bytes=10000-");
    assert_eq!(outside.status, 416);
    assert!(!outside.headers.contains("content-length"));
    assert_eq!(outside.headers.get_all("content-range").count(), 1);
    assert_eq!(outside.headers.get("content-range"), Some("bytes */10000"));
    assert_eq!(outside.headers.get_all("accept-ranges").count(), 1);
    // A range that is ignored (200): the whole body keeps its length, and
    // `Accept-Ranges` is ours.
    let whole = ask("bytes=5-2");
    assert_eq!(whole.status, 200);
    assert_eq!(whole.headers.get("content-length"), Some("10000"));
    assert_eq!(whole.headers.get_all("accept-ranges").count(), 1);
    assert_eq!(whole.headers.get("accept-ranges"), Some("bytes"));
}

/// M16 step 2b: `received_bytes` counts what the network delivered. It never
/// decreases, and at the cache's cap, where `peak_cached_bytes` stands still,
/// it still grows with every byte that comes (the quiet check of the owner
/// and `stalled` rely on it).
#[test]
fn received_bytes_grow_while_the_cache_stands_at_its_cap() {
    let length = 3 * MIB;
    let server = TestServer::start(vec![(
        "/live.mp3",
        Route::bytes(pattern(length)).without_ranges(),
    )]);
    let loader = loader();
    let opts = options(MIB, 256 * 1024, ReadAhead::Bytes(MIB as u64));
    let mut resource = loader.open_media_with(request(server.url("/live.mp3")), opts);
    let handle = resource.handle();
    let mut buf = vec![0u8; 40_000];
    let mut total = 0usize;
    let mut last = 0;
    let mut at_cap_from = None;
    while total < length {
        let n = resource.read(&mut buf).unwrap();
        assert!(n > 0, "the stream ended at {total}");
        total += n;
        let stats = handle.stats();
        assert!(stats.received_bytes >= last, "{stats:?}");
        assert!(stats.received_bytes >= total as u64, "{stats:?}");
        last = stats.received_bytes;
        if stats.peak_cached_bytes >= MIB && at_cap_from.is_none() {
            at_cap_from = Some((stats.peak_cached_bytes, stats.received_bytes));
        }
    }
    let stats = handle.stats();
    // The peak reached the cap and stayed; the count went on to the end.
    let (peak, received) = at_cap_from.expect("the cache reached its cap");
    assert_eq!(stats.peak_cached_bytes, peak, "{stats:?}");
    assert!(stats.peak_cached_bytes <= MIB + BLOCK, "{stats:?}");
    assert!(stats.received_bytes > received, "{stats:?}");
    assert_eq!(stats.received_bytes, length as u64, "{stats:?}");
}

/// M16 step 2e fix round: the last block of a resource that has a size is
/// short and complete; a probe for more bytes than are left is ready there
/// (the end is within them) before any read has met the end.
#[test]
fn the_ready_probe_treats_a_short_complete_block_as_the_end() {
    let length = BLOCK + 3_000;
    let server = TestServer::start(vec![("/a.bin", Route::bytes(pattern(length)))]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/a.bin")));
    let probe = resource.ready_probe(4_096).expect("a network resource");
    let mut buf = vec![0u8; BLOCK];
    let mut got = 0;
    while got < BLOCK {
        let n = resource.read(&mut buf[..BLOCK - got]).unwrap();
        assert!(n > 0);
        got += n;
    }
    // 3,000 bytes are left, fewer than the probe asks for.
    wait_for("the last block", || probe());
}

/// M16 step 2e: the ready probe tells whether the next read would wait.
#[test]
fn the_ready_probe_tells_whether_the_next_read_would_wait() {
    let length = 6 * 16 * 1024;
    let server = TestServer::start(vec![(
        "/live.mp3",
        Route::bytes(pattern(length))
            .without_ranges()
            // A long pace: the probe at the edge must not see the next part.
            .paced(Duration::from_secs(1)),
    )]);
    let loader = loader();
    let mut resource = loader.open_media(request(server.url("/live.mp3")));
    let probe = resource.ready_probe(1).expect("a network resource");
    // A probe for more bytes than a part of 16 KiB.
    let probe_20k = resource.ready_probe(20_000).expect("a network resource");
    let handle = resource.handle();
    wait_for("the first part", || probe());
    // The part that has arrived is readable, also while its block is not
    // complete; one part is not 20,000 bytes.
    assert!(!probe_20k());
    let mut buf = vec![0u8; BLOCK];
    let mut got = 0;
    while probe() {
        let n = resource.read(&mut buf).unwrap();
        assert!(n > 0);
        got += n;
    }
    assert!((1..BLOCK).contains(&got), "{got}");
    assert!(server.bytes_sent() < BLOCK as u64);
    // The next part arrives: ready again, and the read returns at once.
    wait_for("the next part", || probe());
    assert!(!probe_20k(), "less than 20,000 bytes are left");
    // The next part brings the bytes left over 20,000.
    wait_for("20,000 bytes", || probe_20k());
    assert!(resource.read(&mut buf).unwrap() > 0);
    // A cancelled resource fails its read at once: ready.
    handle.cancel();
    assert!(probe() && probe_20k());
    assert!(resource.read(&mut buf).is_err());
    // Files and memory never wait: no probe.
    assert!(
        MediaResource::from_bytes(vec![1u8; 10])
            .ready_probe(1)
            .is_none()
    );
}
