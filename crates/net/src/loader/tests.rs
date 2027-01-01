//! Unit tests of the loader.

mod integrity;

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use url::Url;

use super::*;
use crate::headers::Headers;
use crate::request::{Destination, RedirectMode};

/// Answers every request with status 200 and the URL path as the body.
/// `/panic` panics, `/block` waits until `release` gets a message.
struct EchoFetcher {
    release: Mutex<Receiver<()>>,
}

impl Fetcher for EchoFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        match request.url.path() {
            "/panic" => panic!("test panic"),
            "/block" => {
                let _ = self.release.lock().unwrap().recv();
            }
            _ => {}
        }
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers: Headers::new(),
            body: request.url.path().as_bytes().to_vec(),
            redirected: false,
        })
    }
}

/// Returns a fetcher and the sender that releases `/block` requests.
fn echo() -> (Arc<EchoFetcher>, Sender<()>) {
    let (sender, receiver) = mpsc::channel();
    let fetcher = EchoFetcher {
        release: Mutex::new(receiver),
    };
    (Arc::new(fetcher), sender)
}

fn request(path: &str) -> Request {
    Request::get(
        Url::parse("https://a.test/").unwrap().join(path).unwrap(),
        Destination::Other,
    )
}

fn no_notify() -> Notify {
    Arc::new(|| {})
}

/// M14 feature 6a: the waker of the media elements queues a completion
/// that no request owns, and one is enough while it is unread.
#[test]
fn a_flood_of_wakeups_queues_one_completion_and_the_next_one_after_the_read() {
    let (fetcher, _release) = echo();
    let notifications = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&notifications);
    let notify: Notify = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let loader = Loader::new(fetcher, 1, notify);
    let waker = loader.waker();
    for _ in 0..1000 {
        waker();
    }
    assert_eq!(notifications.load(Ordering::Relaxed), 1);
    let wake = loader.try_recv().expect("a wake-up completion");
    assert_eq!((wake.id, wake.client), (0, WAKE_CLIENT));
    assert!(loader.try_recv().is_none(), "one completion only");
    // After the read the next wake-up queues again.
    waker();
    assert_eq!(notifications.load(Ordering::Relaxed), 2);
    assert!(loader.try_recv().is_some());
    // A request completes beside the wake-ups.
    let id = loader.start(request("/x"));
    waker();
    let mut clients = Vec::new();
    for _ in 0..2 {
        clients.push(loader.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    assert!(clients.iter().any(|c| c.id == id));
    assert!(clients.iter().any(|c| c.client == WAKE_CLIENT));
}

#[test]
fn several_requests_complete() {
    let (fetcher, _release) = echo();
    let (notified, notifications) = mpsc::channel();
    let notify: Notify = Arc::new(move || {
        let _ = notified.send(());
    });
    let loader = Loader::new(fetcher, 3, notify);
    let mut expected = HashSet::new();
    for i in 0..10 {
        let id = loader.start(request(&format!("/{i}")));
        expected.insert((id, format!("/{i}")));
    }
    let mut seen = HashSet::new();
    for _ in 0..10 {
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        let body = String::from_utf8(completion.result.unwrap().body).unwrap();
        seen.insert((completion.id, body));
    }
    assert_eq!(seen, expected);
    let ids: HashSet<RequestId> = seen.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, (1..=10).collect());
    // One notification per completion.
    for _ in 0..10 {
        notifications.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    assert!(loader.try_recv().is_none());
}

#[test]
fn try_recv_and_recv_timeout_without_completions() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    assert!(loader.try_recv().is_none());
    let id = loader.start(request("/block"));
    let start = Instant::now();
    assert!(loader.recv_timeout(Duration::from_millis(50)).is_none());
    assert!(start.elapsed() >= Duration::from_millis(50));
    assert!(loader.try_recv().is_none());
    release.send(()).unwrap();
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, id);
}

#[test]
fn try_recv_returns_ready_completion() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let id = loader.start(request("/x"));
    let deadline = Instant::now() + Duration::from_secs(10);
    let completion = loop {
        if let Some(completion) = loader.try_recv() {
            break completion;
        }
        assert!(Instant::now() < deadline, "no completion");
        thread::yield_now();
    };
    assert_eq!(completion.id, id);
}

#[test]
fn panic_in_fetcher_becomes_an_error() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let id = loader.start(request("/panic"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, id);
    assert!(matches!(completion.result, Err(NetError::Internal(_))));
    // The worker still runs.
    loader.start(request("/after"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.result.unwrap().body, b"/after");
}

#[test]
fn drop_does_not_wait_for_running_fetches() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher.clone(), 2, no_notify());
    loader.start(request("/block"));
    loader.start(request("/block"));
    loader.start(request("/queued"));
    let start = Instant::now();
    drop(loader);
    assert!(start.elapsed() < Duration::from_secs(1));
    // Release the blocked fetches; the workers then stop.
    release.send(()).unwrap();
    release.send(()).unwrap();
    // The workers hold the last references to the fetcher besides this
    // one; wait until they have stopped.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&fetcher) > 1 {
        assert!(Instant::now() < deadline, "workers did not stop");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn cancel_all_drops_queued_requests() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    // The only worker is either in this fetch or about to start it.
    loader.start(request("/block"));
    let queued = [loader.start(request("/q1")), loader.start(request("/q2"))];
    loader.cancel_all();
    let after = loader.start(request("/after"));
    release.send(()).unwrap();
    // Requests started after the cancellation run; queued requests
    // never complete.
    let mut seen = Vec::new();
    while !seen.contains(&after) {
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        seen.push(completion.id);
    }
    assert!(loader.recv_timeout(Duration::from_millis(50)).is_none());
    assert!(seen.iter().all(|id| !queued.contains(id)), "{seen:?}");
}

#[test]
fn cancel_aborts_a_queued_request_with_a_completion() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let blocked = loader.start(request("/block"));
    let queued = loader.start(request("/q1"));
    let kept = loader.start(request("/q2"));
    loader.cancel(queued);
    release.send(()).unwrap();
    let mut results = HashMap::new();
    while results.len() < 3 {
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        results.insert(completion.id, completion.result);
    }
    assert!(results[&blocked].is_ok());
    assert!(matches!(results[&queued], Err(NetError::Aborted)));
    assert!(results[&kept].is_ok());
}

/// Waits until `condition` holds.
fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timeout: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn running(loader: &Loader, id: RequestId) -> bool {
    matches!(
        loader.shared.states().get(&id),
        Some(JobState::Running(_) | JobState::Detached)
    )
}

#[test]
fn cancel_after_the_completion_keeps_no_entry() {
    // Review fix 5: the worker had passed the point where it looked at
    // the cancelled set, so the id stayed in it.
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let id = loader.start(request("/x"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, id);
    assert!(!loader.cancel(id));
    assert_eq!(loader.tracked_requests(), 0);
}

#[test]
fn cancel_after_cancel_all_keeps_no_entry() {
    // Review fix 5: `abandon_api_fetches` cancels the ids of jobs that
    // `cancel_all` dropped already or will drop.
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let blocked = loader.start(request("/block"));
    wait_for("running", || running(&loader, blocked));
    let queued: Vec<RequestId> = (0..5)
        .map(|i| loader.start(request(&format!("/q{i}"))))
        .collect();
    loader.cancel_all();
    for id in &queued {
        loader.cancel(*id);
    }
    release.send(()).unwrap();
    wait_for("the dropped jobs", || loader.tracked_requests() == 0);
    // Their ids are gone, so a late cancel adds nothing.
    for id in &queued {
        loader.cancel(*id);
    }
    assert_eq!(loader.tracked_requests(), 0);
}

#[test]
fn a_cancelled_running_request_gets_a_new_thread() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let hung = loader.start_api(request("/block"));
    wait_for("running", || running(&loader, hung));
    assert!(loader.cancel(hung));
    // The only worker of the pool is blocked, a new one answers.
    let after = loader.start_api(request("/after"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, after);
    release.send(()).unwrap();
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, hung);
    wait_for("the detached worker ended", || {
        loader.shared.detached.load(Ordering::Relaxed) == 0
    });
    assert_eq!(loader.tracked_requests(), 0);
}

#[test]
fn hung_api_requests_do_not_hold_the_page_loads() {
    // Review fix 3: six requests that never answer took the six
    // workers of the page.
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 2, no_notify());
    for _ in 0..API_WORKERS {
        loader.start_api(request("/block"));
    }
    let page = loader.start(request("/page"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, page);
    for _ in 0..API_WORKERS {
        release.send(()).unwrap();
    }
}

#[test]
fn hung_page_loads_do_not_hold_the_api_requests() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    loader.start(request("/block"));
    let api = loader.start_api(request("/api"));
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, api);
    release.send(()).unwrap();
}

#[test]
fn a_response_over_the_budget_fails_and_the_bytes_return() {
    use crate::budget::ByteBudget;
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let budget = ByteBudget::new(10);
    let mut fits = request("/abcdefgh");
    fits.reservation = Reservation::new(&budget, 5);
    assert!(fits.reservation.is_some());
    let id = loader.start_api(fits);
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(completion.id, id);
    assert!(completion.result.is_ok());
    // The request's bytes went back, the response's stay.
    assert_eq!(budget.used(), 9);
    drop(completion);
    assert_eq!(budget.used(), 0);
    let mut over = request("/abcdefghijk");
    over.reservation = Reservation::new(&budget, 5);
    loader.start_api(over);
    let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(
        completion.result,
        Err(NetError::OverBudget { limit: 10 })
    ));
    drop(completion);
    wait_for("the bytes went back", || budget.used() == 0);
}

#[test]
fn completions_carry_their_client_and_cancel_client_cancels_queued_ones() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let (a, b) = (loader.new_client(), loader.new_client());
    assert!(a != NO_CLIENT && b != NO_CLIENT && a != b);
    // The only worker blocks on the first request of `a`; the others
    // wait in the queue.
    let running = loader.start_for(a, request("/block"));
    wait_for("running", || self::running(&loader, running));
    let queued_a = loader.start_for(a, request("/a"));
    let queued_b = loader.start_for(b, request("/b"));
    assert_eq!(loader.cancel_client(a), 1);
    assert_eq!(loader.cancel_client(NO_CLIENT), 0);
    release.send(()).unwrap();
    let mut seen = HashMap::new();
    for _ in 0..3 {
        let c = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        seen.insert(c.id, (c.client, c.result.is_ok()));
    }
    // The running request ends normally, the queued one of `a` is
    // aborted, the one of `b` runs.
    assert_eq!(seen[&running], (a, true));
    assert_eq!(seen[&queued_a], (a, false));
    assert_eq!(seen[&queued_b], (b, true));
    wait_for("the table is empty", || loader.tracked_requests() == 0);
    assert!(loader.shared.clients().is_empty());
}

/// A sink that sends to a channel.
fn channel_sink() -> (CompletionSink, Receiver<Completion>) {
    let (sender, receiver) = mpsc::channel();
    let sink: CompletionSink = Arc::new(move |completion| {
        let _ = sender.send(completion);
    });
    (sink, receiver)
}

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn the_types_for_other_threads_can_go_there() {
    fn shared<T: Send + Sync>() {}
    shared::<LoaderHandle>();
    shared::<Completion>();
    shared::<CompletionSink>();
}

#[test]
fn a_handle_on_another_thread_gets_its_completions_and_the_page_does_not() {
    let (fetcher, _release) = echo();
    let notified = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&notified);
    let notify: Notify = Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let loader = Loader::new(fetcher, 1, notify);
    let first = loader.next_request_id();
    thread::scope(|scope| {
        // Two handles, the second one made by the first one's thread.
        let (sink, done) = channel_sink();
        let handle = loader.handle(sink);
        scope.spawn(move || {
            let (sink, other_done) = channel_sink();
            let other = handle.sibling(sink);
            assert_ne!(handle.client(), other.client());
            let pairs = [(handle, done), (other, other_done)];
            for (handle, done) in &pairs {
                let mut expected: HashSet<RequestId> = (0..10)
                    .map(|i| handle.start(request(&format!("/{i}"))))
                    .collect();
                while !expected.is_empty() {
                    let completion = done.recv_timeout(WAIT).unwrap();
                    assert!(expected.remove(&completion.id));
                    assert_eq!(completion.client, handle.client());
                    assert!(completion.result.is_ok());
                }
                wait_for("nothing is unsent", || handle.unsent_requests() == 0);
            }
        });
    });
    // The page's numbers do not know the requests.
    assert_eq!(loader.next_request_id(), first);
    assert_eq!((loader.unread_requests(), loader.cancellations()), (0, 0));
    assert!(loader.try_recv().is_none());
    assert_eq!(notified.load(Ordering::Relaxed), 0);
    assert_eq!(loader.tracked_requests(), 0);
}

/// More panics than the pool has threads: each would end one without the guard.
#[test]
fn a_sink_that_panics_ends_no_worker() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let bad = loader.handle(Arc::new(|_| panic!("test panic")));
    for _ in 0..API_WORKERS + 2 {
        bad.start(request("/bad"));
    }
    wait_for("nothing is unsent", || bad.unsent_requests() == 0);
    let (sink, done) = channel_sink();
    let good = loader.handle(sink);
    let id = good.start(request("/good"));
    let completion = done.recv_timeout(WAIT).unwrap();
    assert_eq!(completion.id, id);
    assert!(completion.result.is_ok());
}

/// Many threads make the first API request at the same time: each waits for the
/// threads of the pool, and none fails.
#[test]
fn the_first_requests_of_many_handles_wait_for_the_pool() {
    let (fetcher, _release) = echo();
    let start = std::sync::Barrier::new(16);
    let loader = Loader::new(fetcher, 1, no_notify());
    thread::scope(|scope| {
        for _ in 0..16 {
            let (sink, done) = channel_sink();
            let (handle, start) = (loader.handle(sink), &start);
            scope.spawn(move || {
                start.wait();
                handle.start(request("/x"));
                assert!(done.recv_timeout(WAIT).unwrap().result.is_ok());
            });
        }
    });
    assert_eq!(
        loader.shared.api.started.load(Ordering::Relaxed),
        API_WORKERS
    );
}

/// A handle cancels its own requests only, the running ones too, and the page's
/// `cancel_all` (a navigation) leaves them.
#[test]
fn a_handle_cancels_its_own_requests() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let (sink, done) = channel_sink();
    let handle = loader.handle(sink);
    let (other_sink, other_done) = channel_sink();
    let other = loader.handle(other_sink);
    let blocked: Vec<RequestId> = (0..API_WORKERS)
        .map(|_| other.start(request("/block")))
        .collect();
    wait_for("all threads are busy", || {
        blocked.iter().all(|&id| running(&loader, id))
    });
    let (first, second) = (handle.start(request("/1")), handle.start(request("/2")));
    let page = loader.start_api(request("/page"));
    // Not its own: nothing happens.
    assert!(!handle.cancel(page) && !handle.cancel(blocked[0]));
    assert!(!handle.cancel(first));
    loader.cancel_client(handle.client() + 1000);
    loader.cancel_all();
    // A cancelled running request gives its place to a new thread, which takes the
    // requests that wait.
    assert!(other.cancel(blocked[0]));
    let results: HashMap<_, _> = (0..2)
        .map(|_| done.recv_timeout(WAIT).unwrap())
        .map(|c| (c.id, c.result))
        .collect();
    assert!(matches!(results[&first], Err(NetError::Aborted)));
    assert!(results[&second].is_ok());
    wait_for("the page's request is dropped", || {
        loader.unread_requests() == 0
    });
    // No completion of a request, only the wake-up of the dropped one.
    assert!(
        loader
            .recv_timeout(WAIT)
            .is_some_and(|c| c.client == WAKE_CLIENT)
    );
    assert!(loader.try_recv().is_none());
    // The drop of a handle cancels the rest: the pool has its threads again.
    drop(other);
    handle.start(request("/3"));
    assert!(done.recv_timeout(WAIT).unwrap().result.is_ok());
    for _ in 0..API_WORKERS {
        release.send(()).unwrap();
    }
    for _ in 0..API_WORKERS {
        assert!(other_done.recv_timeout(WAIT).is_ok());
    }
    wait_for("no entry is left", || loader.tracked_requests() == 0);
}

/// The sink of a request that was started with a reserved id gets that id, in whatever
/// order the ids start.
#[test]
fn a_request_starts_with_its_reserved_id() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let (sender, receiver) = mpsc::channel();
    let sender = Mutex::new(sender);
    let handle = loader.handle(Arc::new(move |completion| {
        sender.lock().unwrap().send(completion).unwrap();
    }));
    let first = handle.reserve_id();
    let second = handle.start(request("/2"));
    assert!(first < second);
    handle.start_as(first, request("/1"));
    let mut paths = HashMap::new();
    for _ in 0..2 {
        let completion = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        paths.insert(completion.id, completion.result.unwrap().body);
    }
    assert_eq!(paths[&first], b"/1");
    assert_eq!(paths[&second], b"/2");
}

/// The loader goes first: its threads end although the handle is there, the request
/// that runs completes, those that wait fail, and so does a later one.
#[test]
fn a_handle_that_outlives_the_loader_keeps_no_thread() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let (sink, done) = channel_sink();
    let handle = loader.handle(sink);
    let blocked: Vec<RequestId> = (0..API_WORKERS)
        .map(|_| handle.start(request("/block")))
        .collect();
    wait_for("all threads are busy", || {
        blocked.iter().all(|&id| running(&loader, id))
    });
    let waiting = handle.start(request("/waits"));
    let shared = Arc::downgrade(&loader.shared);
    drop(loader);
    let after = handle.start(request("/after"));
    let failed = done.recv_timeout(WAIT).unwrap();
    assert_eq!(failed.id, after);
    assert!(matches!(failed.result, Err(NetError::Aborted)));
    for _ in 0..API_WORKERS {
        release.send(()).unwrap();
    }
    for _ in 0..=API_WORKERS {
        let completion = done.recv_timeout(WAIT).unwrap();
        match completion.result {
            Ok(_) => assert!(blocked.contains(&completion.id)),
            Err(error) => {
                assert_eq!(completion.id, waiting);
                assert!(matches!(error, NetError::Aborted));
            }
        }
    }
    // Each thread of the pools holds the shared state: only the handle's is left.
    wait_for("the threads end", || shared.strong_count() == 1);
    assert_eq!(handle.unsent_requests(), 0);
    drop(handle);
    assert_eq!(shared.strong_count(), 0);
    // A handle whose first request comes after the end starts no thread.
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let (sink, done) = channel_sink();
    let handle = loader.handle(sink);
    drop(loader);
    handle.start(request("/x"));
    assert!(done.try_recv().unwrap().result.is_err());
    assert_eq!(handle.shared.api.started.load(Ordering::Relaxed), 0);
}

#[test]
fn zero_workers_means_one() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 0, no_notify());
    loader.start(request("/x"));
    assert!(loader.recv_timeout(Duration::from_secs(10)).is_some());
}

#[test]
fn a_pool_without_threads_fails_its_requests() {
    // As when no thread could start: the request does not wait for ever.
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let empty = Pool::new(PoolKind::Api);
    let id = loader
        .shared
        .enqueue(&empty, NO_CLIENT, Owner::Loader, request("/x"));
    let completion = loader.try_recv().expect("the failure is queued at once");
    assert_eq!(completion.id, id);
    assert!(matches!(completion.result, Err(NetError::Internal(_))));
    assert_eq!(loader.tracked_requests(), 0);
    assert_eq!(loader.unread_requests(), 0);
}

/// A slow rule marks the completion; the loader does not wait (M15 step
/// 6b): the answers of the requests that the rule delays arrive at once,
/// in the order that the fetches end, with their lateness.
#[test]
fn a_slow_rule_marks_the_completion_without_waiting() {
    use crate::slow::{Late, SlowFetcher, SlowRules};
    let (fetcher, _release) = echo();
    let rules =
        SlowRules::parse_all(&["after=1,count=2,delay=6000,match=/late"]).expect("the rule parses");
    let loader = Loader::new(Arc::new(SlowFetcher::new(fetcher, rules)), 1, no_notify());
    let paths = ["/late/0", "/late/1", "/late/2", "/late/3", "/other"];
    let ids: Vec<RequestId> = paths.iter().map(|p| loader.start(request(p))).collect();
    let started = Instant::now();
    let mut late = HashMap::new();
    for _ in &ids {
        let completion = loader.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(completion.result.is_ok());
        late.insert(completion.id, completion.late);
    }
    assert!(started.elapsed() < Duration::from_secs(5), "no waiting");
    let six_seconds = Some(Late::After(Duration::from_millis(6000)));
    let want = [None, six_seconds, six_seconds, None, None];
    for (id, want) in ids.iter().zip(want) {
        assert_eq!(late[id], want, "request {id}");
    }
    assert_eq!(loader.unread_requests(), 0);
}

/// The body of `/stream` blocks in its read until `release` gets a
/// message, then panics (`/stream/panic`), fails (`/stream/fail`) or
/// ends.
struct BlockingBodyFetcher {
    releases: Mutex<Vec<Receiver<()>>>,
}

struct BlockingBody {
    release: Receiver<()>,
    then: &'static str,
}

impl Read for BlockingBody {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        let _ = self.release.recv();
        match self.then {
            "panic" => panic!("test panic in a body read"),
            "fail" => Err(std::io::Error::other("test failure")),
            _ => Ok(0),
        }
    }
}

impl Fetcher for BlockingBodyFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        Err(NetError::Internal(format!("{}: only streams", request.url)))
    }

    fn fetch_stream(&self, request: &Request) -> Result<crate::StreamResponse, NetError> {
        let release = self
            .releases
            .lock()
            .unwrap()
            .pop()
            .expect("a release per request");
        let then = match request.url.path() {
            "/stream/panic" => "panic",
            "/stream/fail" => "fail",
            _ => "end",
        };
        Ok(crate::StreamResponse {
            head: Response {
                url: request.url.clone(),
                status: 200,
                headers: Headers::new(),
                body: Vec::new(),
                redirected: false,
            },
            body: Box::new(BlockingBody { release, then }),
        })
    }
}

/// A loader over [`BlockingBodyFetcher`] for `n` requests, and the senders
/// that release their bodies (the last request gets the first sender).
fn blocking_bodies(n: usize) -> (Loader, Vec<Sender<()>>) {
    let (senders, receivers): (Vec<_>, Vec<_>) = (0..n).map(|_| mpsc::channel()).unzip();
    let fetcher = BlockingBodyFetcher {
        releases: Mutex::new(receivers),
    };
    (Loader::new(Arc::new(fetcher), 1, no_notify()), senders)
}

/// Starts an API request of `path` whose body arrives in parts and waits
/// for its head.
fn start_streamed(loader: &Loader, path: &str) -> (RequestId, Arc<Incoming>) {
    let incoming = Incoming::new(None);
    let mut request = request(path);
    request.incoming = Some(Arc::clone(&incoming));
    let id = loader.start_api(request);
    let head = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(head.id, id);
    assert!(head.result.is_ok());
    (id, incoming)
}

/// M22 step 6 review (S1): the page's first read of `body` moves the
/// worker out of the pool at once, while it sits in a blocking read; a
/// cancel gives its place among the streaming bodies back at once.
#[test]
fn stream_mode_frees_the_place_while_the_worker_blocks() {
    let (loader, senders) = blocking_bodies(1);
    let (id, incoming) = start_streamed(&loader, "/stream");
    assert!(running(&loader, id));
    incoming.want_stream();
    assert_eq!(loader.shared.states().get(&id), Some(&JobState::Streaming));
    assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 1);
    incoming.cancel();
    assert_eq!(
        loader.shared.states().get(&id),
        Some(&JobState::CancelledStream)
    );
    assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 0);
    assert_eq!(loader.shared.detached_streams.load(Ordering::Relaxed), 1);
    for sender in &senders {
        sender.send(()).unwrap();
    }
    wait_for("the worker ends", || {
        loader.tracked_requests() == 0
            && loader.shared.detached_streams.load(Ordering::Relaxed) == 0
    });
}

/// M22 step 6 review (S1): past [`MAX_STREAMING_BODIES`] the stream hook
/// fails and the body is pinned to collect mode; the job stays in the
/// pool.
#[test]
fn past_the_limit_a_body_stays_in_collect_mode() {
    let n = MAX_STREAMING_BODIES + 1;
    let (loader, senders) = blocking_bodies(n);
    let mut bodies = Vec::new();
    for i in 0..n {
        let (id, incoming) = start_streamed(&loader, &format!("/stream?{i}"));
        incoming.want_stream();
        bodies.push((id, incoming));
    }
    let streaming = bodies
        .iter()
        .filter(|(id, _)| loader.shared.states().get(id) == Some(&JobState::Streaming))
        .count();
    assert_eq!(streaming, MAX_STREAMING_BODIES);
    let (last, _) = bodies.last().unwrap();
    assert!(running(&loader, *last));
    for sender in &senders {
        sender.send(()).unwrap();
    }
    wait_for("all workers end", || {
        loader.tracked_requests() == 0 && loader.shared.streaming.load(Ordering::Relaxed) == 0
    });
}

/// M22 step 6 review (S3): a panic of the body's reader fails the body;
/// the job leaves the table and the count of streaming bodies.
#[test]
fn a_panic_in_a_body_read_fails_the_body() {
    let (loader, senders) = blocking_bodies(2);
    let (_, incoming) = start_streamed(&loader, "/stream/panic");
    incoming.want_stream();
    assert_eq!(loader.shared.streaming.load(Ordering::Relaxed), 1);
    let reader = incoming.open_cursor();
    senders[1].send(()).unwrap();
    wait_for("the end of the body", || incoming.end().is_some());
    assert!(matches!(
        incoming.take(reader, 10).end,
        Some(BodyEnd::Failed(_))
    ));
    wait_for("the job ends", || {
        loader.tracked_requests() == 0 && loader.shared.streaming.load(Ordering::Relaxed) == 0
    });
    // The loader goes on.
    let (_, next) = start_streamed(&loader, "/stream");
    senders[0].send(()).unwrap();
    wait_for("the end of the next body", || {
        next.end() == Some(BodyEnd::Complete)
    });
}

#[test]
fn every_cancel_call_is_counted() {
    let (fetcher, _release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    assert_eq!(loader.cancellations(), 0);
    loader.cancel(12345);
    loader.cancel_client(NO_CLIENT);
    loader.cancel_client(loader.new_client());
    loader.cancel_all();
    assert_eq!(loader.cancellations(), 4);
}

#[test]
fn the_unread_count_covers_queued_and_running_requests() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    loader.start(request("/block"));
    loader.start(request("/x"));
    assert_eq!(loader.unread_requests(), 2);
    release.send(()).unwrap();
    for _ in 0..2 {
        loader.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    assert_eq!(loader.unread_requests(), 0);
}

/// The worker is still in the call that sent the last completion (here in
/// `notify`; without the block it can lose the CPU there) when the owner has
/// read it: the owner must not see an open request, because nothing comes
/// that would end its wait.
#[test]
fn a_read_completion_counts_no_more_while_its_worker_still_sends() {
    let (fetcher, _release) = echo();
    let (go, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let notify: Notify = Arc::new(move || {
        let _ = blocked.lock().unwrap().recv();
    });
    let loader = Loader::new(fetcher, 1, notify);
    loader.start(request("/x"));
    assert!(loader.recv_timeout(Duration::from_secs(10)).is_some());
    assert_eq!(loader.unread_requests(), 0);
    drop(go);
}

/// An owner that waits because a request counts wakes up when the request
/// goes without a completion.
#[test]
fn a_request_that_cancel_all_dropped_wakes_the_owner() {
    let (fetcher, release) = echo();
    let loader = Loader::new(fetcher, 1, no_notify());
    let running = loader.start(request("/block"));
    wait_for("the worker is busy", || self::running(&loader, running));
    loader.start(request("/dropped"));
    loader.cancel_all();
    release.send(()).unwrap();
    let first = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(first.id, running);
    let wake = loader.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(wake.client, WAKE_CLIENT);
    assert_eq!(loader.unread_requests(), 0);
}

// ----- Shared downloads -----

/// Counts its requests and answers with the path and `ACAO: *`; `/block`
/// waits for `release`, `/fail` fails, `/redirect` goes to `/ab`.
struct CountingFetcher {
    count: AtomicUsize,
    release: Mutex<Receiver<()>>,
}

impl Fetcher for CountingFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.count.fetch_add(1, Ordering::SeqCst);
        if request.url.path() == "/block" {
            let _ = self.release.lock().unwrap().recv();
        }
        if request.url.path() == "/fail" {
            return Err(NetError::ConnectionFailed("no".to_string()));
        }
        if request.url.path() == "/redirect" {
            return Ok(Response {
                url: request.url.clone(),
                status: 302,
                headers: [("location", "/ab")].into_iter().collect(),
                body: Vec::new(),
                redirected: false,
            });
        }
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers: [
                ("Access-Control-Allow-Origin".to_owned(), "*".to_owned()),
                ("X-Hidden".to_owned(), "1".to_owned()),
            ]
            .into_iter()
            .collect(),
            body: request.url.path().repeat(100).into_bytes(),
            redirected: false,
        })
    }
}

fn counting() -> (Arc<CountingFetcher>, Sender<()>, Loader) {
    let (sender, receiver) = mpsc::channel();
    let fetcher = Arc::new(CountingFetcher {
        count: AtomicUsize::new(0),
        release: Mutex::new(receiver),
    });
    let loader = Loader::new(Arc::clone(&fetcher) as Arc<dyn Fetcher>, 1, no_notify());
    (fetcher, sender, loader)
}

fn shared_request(path: &str, share: Share) -> Request {
    let mut request = request(path);
    request.share = Some(share);
    request
}

fn next(loader: &Loader) -> Completion {
    loader.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn a_kept_download_answers_one_later_request() {
    let (fetcher, _release, loader) = counting();
    let download = SharedDownload::new(true);
    loader.start(shared_request("/ab", Share::lead(&download)));
    let own = next(&loader).result.unwrap();
    assert_eq!(own.body.len(), KEPT_PREFIX);
    assert_eq!(download.kept_bytes(), 300);
    let id = loader.start(shared_request("/ab", Share::follow(&download)));
    let taken = next(&loader);
    assert_eq!((taken.id, taken.result.unwrap().body.len()), (id, 300));
    assert_eq!(fetcher.count.load(Ordering::SeqCst), 1);
    assert_eq!(
        (loader.unread_requests(), loader.tracked_requests()),
        (0, 0)
    );
    // The second one finds nothing and asks the server.
    loader.start(shared_request("/ab", Share::follow(&download)));
    assert_eq!(next(&loader).result.unwrap().body.len(), 300);
    assert_eq!(fetcher.count.load(Ordering::SeqCst), 2);
}

/// A request with another mode, other credentials or another origin is fetched
/// on its own, whatever the document asked for.
#[test]
fn a_follower_has_the_terms_of_the_leader() {
    type Change = fn(&mut Request);
    let (fetcher, _release, loader) = counting();
    let changes: [(&str, Change); 4] = [
        ("same", |_| {}),
        ("mode", |r| r.mode = crate::RequestMode::Cors),
        ("credentials", |r| {
            r.credentials = crate::CredentialsMode::Omit;
        }),
        ("origin", |r| {
            r.initiator = Some(Url::parse("https://other.test/").unwrap().origin());
        }),
    ];
    for (name, change) in changes {
        let download = SharedDownload::new(true);
        loader.start(shared_request("/ab", Share::lead(&download)));
        assert!(next(&loader).result.is_ok());
        fetcher.count.store(0, Ordering::SeqCst);
        let mut follower = shared_request("/ab", Share::follow(&download));
        change(&mut follower);
        loader.start(follower);
        let _ = next(&loader);
        let own = usize::from(name != "same");
        assert_eq!(fetcher.count.load(Ordering::SeqCst), own, "{name}");
    }
}

/// The leader followed a redirect: a follower with another redirect mode gets
/// what its own request would have got (measured in Chromium).
#[test]
fn followers_keep_their_redirect_mode() {
    let (fetcher, _release, loader) = counting();
    for (mode, path) in [
        (RedirectMode::Follow, "/redirect"),
        (RedirectMode::Error, "/redirect"),
        (RedirectMode::Manual, "/redirect"),
        (RedirectMode::Error, "/ab"),
        (RedirectMode::Manual, "/ab"),
    ] {
        fetcher.count.store(0, Ordering::SeqCst);
        let download = SharedDownload::new(true);
        loader.start(shared_request(path, Share::lead(&download)));
        assert!(next(&loader).result.is_ok());
        let requests = fetcher.count.load(Ordering::SeqCst);
        let mut follower = shared_request(path, Share::follow(&download));
        follower.redirect = mode;
        follower.exposed_to_script = true;
        let url = follower.url.clone();
        loader.start_api(follower);
        let taken = next(&loader);
        assert_eq!(fetcher.count.load(Ordering::SeqCst), requests);
        match (mode, path) {
            (RedirectMode::Error, "/redirect") => {
                assert!(matches!(taken.result, Err(NetError::Blocked(_))));
            }
            (RedirectMode::Manual, "/redirect") => {
                let response = taken.result.unwrap();
                assert_eq!(taken.kind, ResponseKind::OpaqueRedirect);
                assert_eq!((response.status, response.redirected), (0, false));
                assert_eq!((response.url, response.body.len()), (url, 0));
            }
            _ => assert_eq!(taken.result.unwrap().status, 200),
        }
    }
}

/// The followers wait without a worker: the only one is free for others.
#[test]
fn followers_of_a_running_download_hold_no_worker() {
    let (fetcher, release, loader) = counting();
    let download = SharedDownload::new(false);
    let cors = |share| {
        let mut request = shared_request("/block", share);
        request.initiator = Some(Url::parse("https://b.test/").unwrap().origin());
        request.mode = crate::RequestMode::Cors;
        request.credentials = crate::CredentialsMode::SameOrigin;
        request
    };
    loader.start(cors(Share::lead(&download)));
    let incoming = Incoming::new(None);
    let mut script = cors(Share::follow(&download));
    script.exposed_to_script = true;
    script.incoming = Some(Arc::clone(&incoming));
    let streamed = loader.start_api(script);
    let whole = loader.start(cors(Share::follow(&download)));
    assert!(loader.try_recv().is_none());
    assert_eq!(loader.unread_requests(), 3);
    release.send(()).unwrap();
    let mut done: HashMap<RequestId, Response> = HashMap::new();
    for _ in 0..3 {
        let completion = next(&loader);
        done.insert(completion.id, completion.result.unwrap());
    }
    assert_eq!(done[&whole].body.len(), 600);
    assert_eq!(done[&streamed].body, [] as [u8; 0]);
    wait_for("the body", || incoming.end() == Some(BodyEnd::Complete));
    assert_eq!(incoming.available(incoming.open_cursor()), 600);
    assert_eq!(fetcher.count.load(Ordering::SeqCst), 1);
    wait_for("no request", || {
        loader.unread_requests() == 0 && loader.tracked_requests() == 0
    });
}

#[test]
fn followers_of_a_failed_or_dropped_download_end() {
    let (_fetcher, release, loader) = counting();
    // A failure goes to all.
    let download = SharedDownload::new(true);
    loader.start(shared_request("/fail", Share::lead(&download)));
    assert!(next(&loader).result.is_err());
    loader.start(shared_request("/fail", Share::follow(&download)));
    assert!(next(&loader).result.is_err());
    // A leader that is cancelled in the queue.
    let blocker = loader.start(request("/block"));
    wait_for("the worker", || running(&loader, blocker));
    let client = loader.new_client();
    let queued = SharedDownload::new(true);
    loader.start_for(client, shared_request("/x", Share::lead(&queued)));
    loader.start_for(client, shared_request("/x", Share::follow(&queued)));
    loader.cancel_client(client);
    release.send(()).unwrap();
    assert!(next(&loader).result.is_ok());
    for _ in 0..2 {
        assert!(matches!(next(&loader).result, Err(NetError::Aborted)));
    }
    // `cancel_all` drops both without a completion.
    let blocker = loader.start(request("/block"));
    wait_for("the worker", || running(&loader, blocker));
    let dropped = SharedDownload::new(true);
    loader.start(shared_request("/x", Share::lead(&dropped)));
    loader.start(shared_request("/x", Share::follow(&dropped)));
    loader.cancel_all();
    release.send(()).unwrap();
    assert_eq!(next(&loader).id, blocker);
    wait_for("the queue", || {
        loader.unread_requests() == 0 && loader.tracked_requests() == 0
    });
    // Only the wake-up that ends a wait for them.
    while let Some(completion) = loader.try_recv() {
        assert_eq!(completion.client, WAKE_CLIENT);
    }
}

/// What [`noted`] found.
#[derive(Debug, PartialEq)]
struct Noted {
    thread: String,
    bytes: usize,
}

/// Work that notes its thread and the size of the body.
fn noted() -> Prepare {
    Prepare::new(|response| {
        Some(Box::new(Noted {
            thread: thread::current().name().unwrap_or_default().to_owned(),
            bytes: response.body.len(),
        }))
    })
}

fn prepared_request(path: &str, prepare: Prepare) -> Request {
    let mut request = request(path);
    request.prepare = Some(prepare);
    request
}

/// Neither the caller nor a thread of the network prepares a response, also if a
/// preload has it already.
#[test]
fn a_response_is_prepared_on_a_thread_of_its_own() {
    let (_fetcher, _release, loader) = counting();
    let download = SharedDownload::new(true);
    loader.start(shared_request("/ab", Share::lead(&download)));
    assert!(next(&loader).prepared.is_none());
    let mut follower = prepared_request("/ab", noted());
    follower.share = Some(Share::follow(&download));
    for request in [follower, prepared_request("/ab", noted())] {
        loader.start(request);
        let completion = next(&loader);
        assert_eq!(completion.result.unwrap().body.len(), 300);
        let noted = completion.prepared.unwrap().downcast::<Noted>().unwrap();
        assert!(noted.thread.starts_with("swb-prepare"), "{noted:?}");
        assert_eq!(noted.bytes, 300);
    }
    assert_eq!(
        (loader.unread_requests(), loader.tracked_requests()),
        (0, 0)
    );
}

/// The only thread of the network goes on with the next request while a response is
/// prepared; the request counts as unread until then.
#[test]
fn preparing_holds_no_place_of_the_network() {
    let (_fetcher, _release, loader) = counting();
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let slow = Prepare::new(move |_| {
        let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10));
        Some(Box::new(1_u8))
    });
    let first = loader.start(prepared_request("/a", slow));
    let second = loader.start(request("/b"));
    assert_eq!(next(&loader).id, second);
    assert_eq!(loader.unread_requests(), 1);
    go.send(()).unwrap();
    let completion = next(&loader);
    assert_eq!(
        (completion.id, completion.prepared.is_some()),
        (first, true)
    );
    assert_eq!(loader.unread_requests(), 0);
}

/// Work that panics loses its value, not the response. An error has nothing to prepare.
#[test]
fn a_request_completes_whatever_its_preparation_does() {
    let (_fetcher, _release, loader) = counting();
    loader.start(prepared_request("/a", Prepare::new(|_| panic!("a bug"))));
    let completion = next(&loader);
    assert!(completion.result.is_ok() && completion.prepared.is_none());

    loader.start(prepared_request("/fail", noted()));
    let completion = next(&loader);
    assert!(completion.result.is_err() && completion.prepared.is_none());
}

/// The work that waits when a page cancels its loads, or a document of it goes, is left out.
#[test]
fn cancelled_requests_are_not_prepared() {
    cancel_while_preparing(|loader, _| loader.cancel_all());
    cancel_while_preparing(|loader, client| {
        loader.cancel_client(client);
    });
}

fn cancel_while_preparing(cancel: impl Fn(&Loader, ClientId)) {
    let (_fetcher, _release, loader) = counting();
    let client = loader.new_client();
    let count = Arc::new(AtomicUsize::new(0));
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let work = {
        let count = Arc::clone(&count);
        Prepare::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10));
            None
        })
    };
    // As many as there are threads, and as many that wait in the queue.
    let threads = prepare::threads();
    for _ in 0..2 * threads {
        loader.start_for(client, prepared_request("/a", work.clone()));
    }
    wait_for("the threads to be busy", || {
        count.load(Ordering::SeqCst) == threads && loader.shared.preparing.waiting() == threads
    });
    cancel(&loader, client);
    for _ in 0..2 * threads {
        let _ = go.send(());
    }
    for _ in 0..2 * threads {
        next(&loader);
    }
    assert_eq!(count.load(Ordering::SeqCst), threads);
}

/// The threads of the navigations and of the preparations end with the loader, after the
/// work that runs.
#[test]
fn a_loader_that_goes_keeps_no_thread() {
    let (_fetcher, _release, loader) = counting();
    let (go, wait) = mpsc::channel::<()>();
    let (busy, begun) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let work = Prepare::new(move |_| {
        let _ = busy.send(());
        let _ = wait.lock().unwrap().recv_timeout(WAIT);
        None
    });
    loader.start_navigation(request("/a"));
    assert!(next(&loader).result.is_ok());
    loader.start(prepared_request("/a", work));
    begun.recv_timeout(WAIT).unwrap();
    let shared = Arc::downgrade(&loader.shared);
    drop(loader);
    go.send(()).unwrap();
    wait_for("the threads end", || shared.strong_count() == 0);
}

/// Answers `/a` with a body, `/tao` with `Timing-Allow-Origin`, and every
/// request with the CORS header, so that a cross-origin request passes.
struct TimedFetcher;

impl Fetcher for TimedFetcher {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut headers = Headers::new();
        headers.set("access-control-allow-origin", "*");
        if request.url.path() == "/tao" {
            headers.set("timing-allow-origin", "*");
        }
        if request.url.path() == "/missing" {
            return Err(NetError::ConnectionFailed("refused".to_owned()));
        }
        thread::sleep(Duration::from_millis(5));
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: b"twelve bytes".to_vec(),
            redirected: false,
        })
    }
}

fn timed(path: &str, cross_origin: bool) -> Completion {
    let loader = Loader::new(Arc::new(TimedFetcher), 1, no_notify());
    let mut request = request(path);
    if cross_origin {
        request.initiator = Some(Url::parse("https://page.test/").unwrap().origin());
        request.mode = crate::request::RequestMode::Cors;
        request.credentials = crate::request::CredentialsMode::Omit;
        request.exposed_to_script = true;
    }
    loader.start(request);
    loader.recv_timeout(Duration::from_secs(10)).unwrap()
}

#[test]
fn a_completion_has_the_times_and_sizes_that_the_page_may_know() {
    let completion = timed("/a", false);
    let timing = completion.timing.expect("a timing");
    let details = timing.details.expect("a same-origin response has details");
    assert!(timing.response_end >= Duration::from_millis(5));
    assert!(details.response_start <= timing.response_end);
    assert_eq!(details.redirect_end, None);
    assert_eq!((details.encoded_size, details.decoded_size), (12, 12));
    let body = timing.body.expect("the status of a same-origin response");
    assert_eq!(body.status, 200);
}

#[test]
fn a_response_of_another_origin_keeps_back_the_details_without_the_tao_header() {
    let completion = timed("/a", true);
    let timing = completion
        .timing
        .unwrap_or_else(|| panic!("a timing: {:?}", completion.result));
    assert!(timing.details.is_none());
    assert!(timing.response_end >= Duration::from_millis(5));
    // The response passed the CORS check, so its status is known.
    assert_eq!(timing.body.expect("a CORS response").status, 200);
    let timing = timed("/tao", true).timing.expect("a timing");
    assert_eq!(timing.details.expect("allowed").decoded_size, 12);
}

#[test]
fn an_error_has_no_timing() {
    assert!(timed("/missing", false).timing.is_none());
}

/// A streamed body notes its sizes and its end before it ends.
#[test]
fn a_streamed_body_has_its_sizes_and_end_time_when_it_ends() {
    let (loader, senders) = blocking_bodies(1);
    let (_, incoming) = start_streamed(&loader, "/stream");
    assert!(incoming.outcome().is_none());
    senders[0].send(()).unwrap();
    wait_for("the end of the body", || {
        incoming.end() == Some(BodyEnd::Complete)
    });
    let outcome = incoming.outcome().expect("an outcome before the end");
    assert_eq!(outcome.sizes, Some((0, 0)));
    assert!(outcome.end > Duration::ZERO);
}
