//! The ways around [`Request::integrity`] in the loader (ADR 0176): a body that
//! arrives in parts, and each place in a download that several requests share.

use super::*;
use crate::integrity::Integrity;
use crate::{CredentialsMode, RequestMode};

/// The hash of `text`, or of another text if not `good`.
fn hash_of(text: &str, good: bool) -> Arc<Integrity> {
    use sha2::Digest;
    let mut bytes = sha2::Sha256::digest(text).to_vec();
    if !good {
        bytes[0] ^= 1;
    }
    let digest = crate::integrity::encode(&bytes);
    Integrity::of_element(&format!("sha256-{digest}")).unwrap()
}

/// The hash of the answer of the [`CountingFetcher`] for `path`.
fn hash(path: &str, good: bool) -> Arc<Integrity> {
    hash_of(&path.repeat(100), good)
}

fn is_refused(completion: &Completion) -> bool {
    matches!(completion.result, Err(NetError::Integrity(_))) && completion.reservation.is_none()
}

#[test]
fn a_wrong_hash_fails_the_request() {
    let (_fetcher, _release, loader) = counting();
    for good in [true, false] {
        let mut request = request("/ab");
        request.integrity = Some(hash("/ab", good));
        loader.start(request);
        assert_eq!(is_refused(&next(&loader)), !good);
    }
}

/// A page must not read the first parts of a body whose end is wrong: nothing
/// arrives before the check.
#[test]
fn a_body_in_parts_is_checked_before_its_head() {
    let (_fetcher, _release, loader) = counting();
    let budget = ByteBudget::new(100_000);
    for good in [true, false] {
        let incoming = Incoming::new(None);
        let mut request = request("/ab");
        request.integrity = Some(hash("/ab", good));
        request.incoming = Some(Arc::clone(&incoming));
        request.exposed_to_script = true;
        request.reservation = Reservation::new(&budget, 10);
        let id = loader.start_api(request);
        let head = next(&loader);
        assert_eq!((head.id, is_refused(&head)), (id, !good));
        if good {
            wait_for("the body", || incoming.end() == Some(BodyEnd::Complete));
        }
        let cursor = incoming.open_cursor();
        assert_eq!(incoming.available(cursor), if good { 300 } else { 0 });
        incoming.cancel();
        drop((head, incoming));
        wait_for("the memory", || budget.used() == 0);
    }
    assert_eq!(loader.tracked_requests(), 0);
}

/// The leading request and its followers have their own wishes, also when the
/// response waits for its follower.
#[test]
fn each_request_of_a_shared_download_is_checked() {
    let wishes = [None, Some(true), Some(false)];
    for keep in [false, true] {
        for leader in wishes {
            for follower in wishes {
                let (fetcher, release, loader) = counting();
                let wish = |good: Option<bool>| good.map(|good| hash("/block", good));
                let download = SharedDownload::new(keep);
                let mut first = shared_request("/block", Share::lead(&download));
                first.integrity = wish(leader);
                let first = loader.start(first);
                if keep {
                    release.send(()).unwrap();
                    assert_eq!(is_refused(&next(&loader)), leader == Some(false));
                }
                let mut second = shared_request("/block", Share::follow(&download));
                second.integrity = wish(follower);
                let second = loader.start(second);
                if !keep {
                    release.send(()).unwrap();
                    let completion = next(&loader);
                    assert_eq!(completion.id, first);
                    assert_eq!(is_refused(&completion), leader == Some(false));
                }
                let completion = next(&loader);
                assert_eq!(completion.id, second);
                assert_eq!(is_refused(&completion), follower == Some(false));
                assert_eq!(fetcher.count.load(Ordering::SeqCst), 1);
            }
        }
    }
}

/// A follower whose own request would end in an opaque response is refused, also
/// if the same hash passed for the leader.
#[test]
fn a_passed_hash_does_not_open_an_opaque_redirect() {
    let (_fetcher, _release, loader) = counting();
    let download = SharedDownload::new(true);
    let mut leader = shared_request("/redirect", Share::lead(&download));
    leader.integrity = Some(hash("/ab", true));
    let mut follower = shared_request("/redirect", Share::follow(&download));
    follower.integrity.clone_from(&leader.integrity);
    follower.redirect = RedirectMode::Manual;
    follower.exposed_to_script = true;
    loader.start(leader);
    assert!(next(&loader).result.is_ok());
    loader.start(follower);
    assert!(is_refused(&next(&loader)));
}

#[test]
fn another_origin_needs_cors() {
    let (_fetcher, _release, loader) = counting();
    let nothing = Integrity::of_fetch("md5-abcd");
    // The mode, the hash, for a script; and whether it loads.
    let cases = [
        (RequestMode::NoCors, Some(hash("/ab", true)), false, false),
        (RequestMode::Cors, Some(hash("/ab", true)), false, true),
        (RequestMode::Cors, Some(hash("/ab", false)), false, false),
        (RequestMode::NoCors, Some(hash("/ab", true)), true, false),
        (RequestMode::NoCors, nothing.clone(), true, false),
        (RequestMode::Cors, nothing, true, true),
    ];
    for (index, (mode, integrity, script, loads)) in cases.into_iter().enumerate() {
        let mut request = request("/ab");
        request.initiator = Some(Url::parse("https://b.test/").unwrap().origin());
        request.mode = mode;
        request.credentials = CredentialsMode::SameOrigin;
        request.integrity = integrity;
        request.exposed_to_script = script;
        loader.start(request);
        assert_eq!(!is_refused(&next(&loader)), loads, "case {index}");
    }
}
