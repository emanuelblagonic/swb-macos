//! The host against a fake GPU process (ADR 0060 section 11): a thread that
//! speaks the protocol over the socket pairs and answers, hangs, crashes or
//! misbehaves as a test asks. Deadlines, kills, restarts and blame counts,
//! without a driver.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::process::Launcher;
use super::{
    Channel, Event, GpuHost, HOST_CHANNEL_LIMIT, HostConfig, HostError, Loss, WORKER_CHANNEL_LIMIT,
};
use crate::enums::ErrorCode;
use crate::message::{ContextAttributes, Ready, ToBrowser, ToGpu};
use crate::{BUILD_ID, Command, PROTOCOL_VERSION, ReadRequest, receive, send};

/// What the fake process does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Behavior {
    /// Answers everything.
    Normal,
    /// Answers all but flushes (an endless shader).
    HangOnFlush,
    /// Ends (all its sockets close) at a flush.
    CrashOnFlush,
    /// Ends after its Hello, before Ready.
    NotReady,
    /// Answers Hello with another build id.
    OtherBuild,
    /// Answers a flush with a `Consumed` of a flush that was never sent.
    Malformed,
    /// Like `HangOnFlush`, and ends (all its sockets close) at a present.
    HangThenCrashOnPresent,
    /// Makes a context, then never reads its channel again.
    StopReading,
    /// Sends the answer to a present byte by byte, one each 200 ms.
    SlowPresent,
    /// Sends errors without an end in place of the answer to a present.
    FloodOnPresent,
    /// Ends a channel at its first message, as the GPU process ends every
    /// channel (a shutdown of the socket); the process goes on.
    #[cfg(target_os = "macos")]
    EndChannel,
}

/// The state of one fake process.
struct Fake {
    behavior: Behavior,
    control: UnixStream,
    channels: Mutex<Vec<UnixStream>>,
}

impl Fake {
    /// Closes every socket, as the end of a process does.
    fn end(&self) {
        let _ = self.control.shutdown(std::net::Shutdown::Both);
        for socket in self.channels.lock().expect("not poisoned").iter() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// Counts the fake processes that were started and that ended.
#[derive(Default)]
struct Counts {
    started: AtomicU32,
    ended: AtomicU32,
}

fn fake_process(control: &UnixStream, behavior: Behavior, counts: &Counts) {
    counts.started.fetch_add(1, Ordering::SeqCst);
    let fake = Arc::new(Fake {
        behavior,
        control: control.try_clone().expect("a clone"),
        channels: Mutex::new(Vec::new()),
    });
    serve_control(&fake, control);
    fake.end();
    counts.ended.fetch_add(1, Ordering::SeqCst);
}

fn serve_control(fake: &Arc<Fake>, control: &UnixStream) {
    let Ok(hello) = receive::<ToGpu>(control) else {
        return;
    };
    assert!(matches!(hello.message, ToGpu::Hello { .. }));
    let build_id = if fake.behavior == Behavior::OtherBuild {
        BUILD_ID ^ 1
    } else {
        BUILD_ID
    };
    let hello = ToBrowser::Hello {
        version: PROTOCOL_VERSION,
        build_id,
    };
    if send(control, &hello, &[]).is_err() || fake.behavior == Behavior::NotReady {
        return;
    }
    let ready = Ready {
        renderer: "fake".to_owned(),
        robust_access: true,
        ..Ready::default()
    };
    if send(control, &ToBrowser::Ready(Box::new(ready)), &[]).is_err() {
        return;
    }
    while let Ok(received) = receive::<ToGpu>(control) {
        let Some(fd) = received.files.into_iter().next() else {
            return;
        };
        let socket = UnixStream::from(fd);
        fake.channels
            .lock()
            .expect("not poisoned")
            .push(socket.try_clone().expect("a clone"));
        let fake = Arc::clone(fake);
        std::thread::spawn(move || serve_channel(&fake, &socket));
    }
}

fn serve_channel(fake: &Fake, socket: &UnixStream) {
    while let Ok(received) = receive::<ToGpu>(socket) {
        let created = matches!(received.message, ToGpu::CreateContext { .. });
        #[cfg(target_os = "macos")]
        if fake.behavior == Behavior::EndChannel {
            let _ = socket.shutdown(std::net::Shutdown::Both);
            return;
        }
        let answers = match received.message {
            ToGpu::CreateContext { context, .. } => vec![ToBrowser::ContextCreated {
                context,
                result: Ok(()),
            }],
            ToGpu::Flush {
                buffer, sequence, ..
            } => match fake.behavior {
                Behavior::HangOnFlush | Behavior::HangThenCrashOnPresent => Vec::new(),
                Behavior::CrashOnFlush => {
                    fake.end();
                    return;
                }
                Behavior::Malformed => vec![ToBrowser::Consumed {
                    buffer,
                    sequence: sequence + 100,
                }],
                _ => vec![
                    ToBrowser::Consumed { buffer, sequence },
                    ToBrowser::Completed { sequence },
                ],
            },
            ToGpu::Present { .. } if fake.behavior == Behavior::HangThenCrashOnPresent => {
                fake.end();
                return;
            }
            ToGpu::Present { context, sequence } if fake.behavior == Behavior::SlowPresent => {
                let answer = ToBrowser::Presented { context, sequence };
                let (mut out, end) = UnixStream::pair().expect("a pair");
                send(&end, &answer, &[]).expect("a send");
                drop(end);
                let mut bytes = Vec::new();
                out.read_to_end(&mut bytes).expect("the bytes");
                for byte in bytes {
                    if (&*socket).write_all(&[byte]).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                Vec::new()
            }
            ToGpu::Present { context, .. } if fake.behavior == Behavior::FloodOnPresent => {
                let codes = vec![ErrorCode::InvalidOperation];
                let flood = ToBrowser::Errors { context, codes };
                while send(socket, &flood, &[]).is_ok() {}
                return;
            }
            ToGpu::Present { context, sequence } => {
                vec![ToBrowser::Presented { context, sequence }]
            }
            ToGpu::Read {
                context, sequence, ..
            } => vec![ToBrowser::ReadDone {
                context,
                sequence,
                ok: true,
            }],
            _ => Vec::new(),
        };
        for answer in answers {
            if send(socket, &answer, &[]).is_err() {
                return;
            }
        }
        if fake.behavior == Behavior::StopReading && created {
            std::thread::sleep(Duration::from_secs(3));
            return;
        }
    }
}

/// A host whose processes are fake ones with `behavior` (each start asks
/// `next` for the behavior), with a short deadline.
fn host_with(next: impl Fn() -> Behavior + Send + Sync + 'static) -> (GpuHost, Arc<Counts>) {
    let counts = Arc::new(Counts::default());
    let shared = Arc::clone(&counts);
    let mut config = HostConfig::new("fake-gpu-process".into());
    config.deadline = Duration::from_millis(300);
    config.launcher = Launcher::Thread(Arc::new(move |control| {
        fake_process(&control, next(), &shared);
    }));
    (GpuHost::new(config), counts)
}

fn host(behavior: Behavior) -> (GpuHost, Arc<Counts>) {
    host_with(move || behavior)
}

fn context(channel: &mut Channel) -> u32 {
    channel
        .create_context(ContextAttributes::default(), 4, 4)
        .expect("a fake context")
}

fn record(channel: &mut Channel, context: u32) {
    channel
        .record(context, &Command::Clear { mask: 0x4000 })
        .expect("a record");
}

fn lost(events: &[Event]) -> Vec<(u32, Loss)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ContextLost { context, loss } => Some((*context, *loss)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_normal_process_answers() {
    let (host, counts) = host(Behavior::Normal);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    record(&mut channel, ctx);
    let sequence = channel.flush().expect("a flush").expect("records");
    channel.wait_completed(sequence).expect("completed");
    assert_eq!(
        channel.take_events(),
        [Event::Completed { sequence }],
        "the flush completed"
    );
    let present = channel.present(ctx).expect("a present");
    channel.wait_presented(ctx, present).expect("presented");
    let mut frame = vec![1u8; 4 * 4 * 4];
    channel.read_frame(ctx, &mut frame).expect("the frame");
    assert!(frame.iter().all(|&b| b == 0), "the fake never wrote it");
    let read = channel
        .read(ctx, ReadRequest::DrawingBuffer { offset: 7 }, 64)
        .expect("a read");
    assert_eq!(read.len(), 64);
    assert!(channel.flush().expect("nothing").is_none());
    assert_eq!(counts.started.load(Ordering::SeqCst), 1);
    assert_eq!(host.process_ends(), 0);
    assert!(channel.webgl_allowed());
}

#[test]
fn many_flushes_wait_for_completion_two_at_a_time() {
    let (host, _) = host(Behavior::Normal);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    let mut last = 0;
    for _ in 0..50 {
        record(&mut channel, ctx);
        last = channel.flush().expect("a flush").expect("records");
    }
    channel.wait_completed(last).expect("completed");
    let completed = channel
        .poll()
        .iter()
        .filter(|e| matches!(e, Event::Completed { .. }))
        .count();
    assert_eq!(completed, 50);
}

/// The records of a long script go to a GPU process that has nothing to do
/// before the script ends; while a flush is on its way they wait for the
/// end of the frame.
#[cfg(target_os = "macos")]
#[test]
fn many_records_are_sent_early_to_an_idle_process() {
    let (host, _) = host(Behavior::Normal);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    record(&mut channel, ctx);
    assert_eq!(channel.last_flush(), None, "one record waits");
    let mut most = 0;
    while channel.last_flush().is_none() {
        record(&mut channel, ctx);
        most += 1;
        assert!(most < 100_000, "an early flush");
    }
    let sequence = channel.last_flush().expect("a flush");
    channel.wait_completed(sequence).expect("completed");
    assert!(channel.flush().expect("nothing").is_none(), "all was sent");

    let (host, _) = self::host(Behavior::HangOnFlush);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    for _ in 0..4 * most {
        record(&mut channel, ctx);
    }
    assert_eq!(channel.last_flush(), Some(1), "no second flush, no wait");
}

#[test]
fn a_late_reply_ends_the_process_and_blames_the_page() {
    let (host, counts) = host(Behavior::HangOnFlush);
    let mut page = Channel::new(&host);
    let mut other = Channel::new(&host);
    let ctx = context(&mut page);
    let other_ctx = context(&mut other);
    record(&mut page, ctx);
    let sequence = page.flush().expect("a flush").expect("records");
    let start = Instant::now();
    assert!(matches!(
        page.wait_completed(sequence),
        Err(HostError::ProcessEnded)
    ));
    let waited = start.elapsed();
    assert!(
        waited >= Duration::from_millis(250) && waited < Duration::from_secs(5),
        "{waited:?}"
    );
    assert_eq!(lost(&page.take_events()), [(ctx, Loss::ProcessEnded)]);
    assert_eq!(page.blame_count(), 1);
    assert!(page.is_lost(ctx));
    // The other page loses its context too, without blame.
    assert_eq!(
        lost(&poll_until_lost(&mut other)),
        [(other_ctx, Loss::ProcessEnded)]
    );
    assert_eq!(other.blame_count(), 0);
    assert_eq!(host.process_ends(), 1);
    // A new context works on a new process.
    let again = context(&mut page);
    assert_ne!(again, ctx);
    assert_eq!(counts.started.load(Ordering::SeqCst), 2);
    wait_until(|| counts.ended.load(Ordering::SeqCst) == 1);
}

#[test]
fn poll_notices_a_passed_deadline_and_takes_replies_that_came_in_time() {
    let (host, _) = host(Behavior::Normal);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    record(&mut channel, ctx);
    let sequence = channel.flush().expect("a flush").expect("records");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(channel.poll(), [Event::Completed { sequence }]);
    assert_eq!(host.process_ends(), 0);

    let (host, _) = host_with(|| Behavior::HangOnFlush);
    let mut channel = Channel::new(&host);
    let ctx = context(&mut channel);
    record(&mut channel, ctx);
    channel.flush().expect("a flush");
    assert!(channel.poll().is_empty(), "not late yet");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(lost(&channel.poll()), [(ctx, Loss::ProcessEnded)]);
    assert_eq!(channel.blame_count(), 1);
}

#[test]
fn three_blames_end_webgl_for_the_page_until_it_navigates() {
    let (host, _) = host(Behavior::HangOnFlush);
    let mut page = Channel::new(&host);
    for blame in 1..=3 {
        let ctx = context(&mut page);
        record(&mut page, ctx);
        let sequence = page.flush().expect("a flush").expect("records");
        assert!(page.wait_completed(sequence).is_err());
        assert_eq!(page.blame_count(), blame);
    }
    assert!(!page.webgl_allowed());
    assert!(matches!(
        page.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::PageBlamed(3))
    ));
    // A new navigation is a new channel with no blame.
    let mut next = Channel::new(&host);
    assert!(next.webgl_allowed());
    context(&mut next);
    assert_eq!(host.process_ends(), 3);
}

/// ADR 0183 section 3: the channel of a worker shares the blame of its
/// page, whichever of the two hangs the process.
#[test]
fn the_channels_of_a_page_share_its_blame() {
    let (host, _) = host(Behavior::HangOnFlush);
    let mut page = Channel::new(&host);
    let mut worker = Channel::of_page(&host, &page.account());
    let mut other = Channel::new(&host);
    for blame in 1..=3 {
        // The worker hangs twice, the page once.
        let guilty = if blame == 2 { &mut page } else { &mut worker };
        let ctx = context(guilty);
        record(guilty, ctx);
        let sequence = guilty.flush().expect("a flush").expect("records");
        assert!(guilty.wait_completed(sequence).is_err());
        assert_eq!(page.blame_count(), blame);
        assert_eq!(worker.blame_count(), blame);
        assert_eq!(other.blame_count(), 0);
    }
    assert!(!page.webgl_allowed() && !worker.webgl_allowed());
    for channel in [&mut page, &mut worker] {
        assert!(matches!(
            channel.create_context(ContextAttributes::default(), 4, 4),
            Err(HostError::PageBlamed(3))
        ));
    }
    // A worker that starts now has no WebGL either.
    let mut late = Channel::of_page(&host, &page.account());
    assert!(matches!(
        late.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::PageBlamed(3))
    ));
    context(&mut other);
}

/// The workers of a page and the host have a limit of connected channels,
/// below the number of channels that the GPU process takes; the page's own
/// channel has a place beside those of its workers; a channel that ends
/// gives its place back.
#[test]
fn the_connected_channels_of_workers_and_of_a_host_have_limits() {
    let (host, _) = host(Behavior::Normal);
    let mut page = Channel::new(&host);
    let mut workers: Vec<Channel> = (0..WORKER_CHANNEL_LIMIT)
        .map(|_| Channel::of_page(&host, &page.account()))
        .collect();
    for worker in &mut workers {
        context(worker);
    }
    assert_eq!(page.account().worker_channels(), WORKER_CHANNEL_LIMIT);
    let mut further = Channel::of_page(&host, &page.account());
    assert!(matches!(
        further.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::TooManyChannels(WORKER_CHANNEL_LIMIT))
    ));
    // The page's own channel does not count there.
    context(&mut page);
    assert_eq!(host.connected_channels(), WORKER_CHANNEL_LIMIT + 1);
    // A channel that never connected has no place.
    drop(Channel::of_page(&host, &page.account()));
    assert_eq!(page.account().worker_channels(), WORKER_CHANNEL_LIMIT);
    workers.pop();
    assert_eq!(page.account().worker_channels(), WORKER_CHANNEL_LIMIT - 1);
    context(&mut further);

    // Other pages fill the host.
    let mut pages = Vec::new();
    while host.connected_channels() < HOST_CHANNEL_LIMIT {
        let mut next = Channel::new(&host);
        context(&mut next);
        pages.push(next);
    }
    let mut late = Channel::new(&host);
    assert!(matches!(
        late.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::TooManyChannels(HOST_CHANNEL_LIMIT))
    ));
    pages.pop();
    context(&mut late);
    assert_eq!(host.process_ends(), 0);
    // The end of a channel ends its link, and with it the place.
    drop((page, workers, further, pages, late));
    assert_eq!(host.connected_channels(), 0);
}

#[test]
fn five_ends_turn_webgl_off_for_the_session() {
    let (host, counts) = host(Behavior::CrashOnFlush);
    for _ in 0..5 {
        // A new page each time, so that no page reaches its own limit.
        let mut page = Channel::new(&host);
        let ctx = context(&mut page);
        record(&mut page, ctx);
        let sequence = page.flush().expect("a flush").expect("records");
        assert!(page.wait_completed(sequence).is_err());
        assert_eq!(page.blame_count(), 1, "its flush had not completed");
    }
    assert_eq!(host.process_ends(), 5);
    assert!(host.disabled().is_some());
    let mut page = Channel::new(&host);
    assert!(!page.webgl_allowed());
    assert!(matches!(
        page.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::Disabled(_))
    ));
    assert_eq!(counts.started.load(Ordering::SeqCst), 5);
}

#[test]
fn a_crash_blames_only_the_pages_with_flushes_in_flight() {
    let (host, _) = host(Behavior::CrashOnFlush);
    let mut idle = Channel::new(&host);
    let idle_ctx = context(&mut idle);
    let mut busy = Channel::new(&host);
    let busy_ctx = context(&mut busy);
    record(&mut busy, busy_ctx);
    let sequence = busy.flush().expect("a flush").expect("records");
    assert!(busy.wait_completed(sequence).is_err());
    assert_eq!(busy.blame_count(), 1);
    assert_eq!(
        lost(&poll_until_lost(&mut idle)),
        [(idle_ctx, Loss::ProcessEnded)]
    );
    assert_eq!(idle.blame_count(), 0);
    assert_eq!(host.process_ends(), 1, "one end, seen by two pages");
}

/// Review case A: the page whose request is the oldest blocks the process,
/// not the page that notices first.
#[test]
fn the_page_with_the_oldest_request_is_blamed_not_the_one_that_notices() {
    let (host, _) = host(Behavior::HangOnFlush);
    let mut culprit = Channel::new(&host);
    let mut other = Channel::new(&host);
    let culprit_ctx = context(&mut culprit);
    let other_ctx = context(&mut other);
    record(&mut culprit, culprit_ctx);
    culprit.flush().expect("a flush").expect("records");
    std::thread::sleep(Duration::from_millis(150));
    record(&mut other, other_ctx);
    let sequence = other.flush().expect("a flush").expect("records");
    // The other page waits and sees its own deadline pass first (the
    // culprit does not look).
    assert!(other.wait_completed(sequence).is_err());
    assert_eq!(other.blame_count(), 0, "it did not block the process");
    assert_eq!(culprit.blame_count(), 1, "its flush is the oldest");
    assert_eq!(host.process_ends(), 1);
}

/// Review case B: a page that was closed while its shader hangs takes the
/// blame (which goes nowhere), and the next page does not.
#[test]
fn a_dropped_page_with_the_oldest_request_takes_the_blame() {
    let (host, _) = host(Behavior::HangOnFlush);
    let mut culprit = Channel::new(&host);
    let culprit_ctx = context(&mut culprit);
    record(&mut culprit, culprit_ctx);
    culprit.flush().expect("a flush").expect("records");
    drop(culprit);
    std::thread::sleep(Duration::from_millis(100));
    let mut next = Channel::new(&host);
    let ctx = context(&mut next);
    record(&mut next, ctx);
    let sequence = next.flush().expect("a flush").expect("records");
    assert!(next.wait_completed(sequence).is_err());
    assert_eq!(next.blame_count(), 0);
    assert_eq!(host.process_ends(), 1);
}

/// Review case C: a crash blames one page of the pages that have a flush
/// pending, the oldest, not all of them.
#[test]
fn a_crash_blames_the_oldest_of_two_pending_flushes() {
    let (host, _) = host(Behavior::HangThenCrashOnPresent);
    let mut first = Channel::new(&host);
    let mut second = Channel::new(&host);
    let mut third = Channel::new(&host);
    let first_ctx = context(&mut first);
    let second_ctx = context(&mut second);
    let third_ctx = context(&mut third);
    record(&mut first, first_ctx);
    first.flush().expect("a flush").expect("records");
    std::thread::sleep(Duration::from_millis(50));
    record(&mut second, second_ctx);
    second.flush().expect("a flush").expect("records");
    let present = third.present(third_ctx).expect("a present");
    assert!(third.wait_presented(third_ctx, present).is_err());
    assert_eq!(first.blame_count(), 1);
    assert_eq!(second.blame_count(), 0);
    assert_eq!(third.blame_count(), 0);
    assert_eq!(host.process_ends(), 1);
}

/// A process that does not read: a send that cannot finish ends the process
/// at the deadline, and the page whose request is the oldest is blamed.
#[test]
fn a_send_to_a_process_that_does_not_read_ends_at_the_deadline() {
    let (host, _) = host(Behavior::StopReading);
    let mut page = Channel::new(&host);
    let ctx = context(&mut page);
    let start = Instant::now();
    let mut result = Ok(0);
    for _ in 0..1_000_000 {
        result = page.present(ctx);
        if result.is_err() {
            break;
        }
    }
    assert!(matches!(result, Err(HostError::ProcessEnded)), "{result:?}");
    let waited = start.elapsed();
    assert!(waited < Duration::from_secs(3), "{waited:?}");
    assert_eq!(page.blame_count(), 1);
    assert_eq!(host.process_ends(), 1);
    assert_eq!(lost(&page.take_events()), [(ctx, Loss::ProcessEnded)]);
}

/// macOS (ADR 0179 section 7): the browser still holds the GPU process's
/// end of the channel socket when the GPU process ends the channel before
/// its first reply. The GPU process ends a channel with a shutdown of the
/// socket, which the browser reads as the end of the stream at once, not
/// at the deadline (10 s here).
#[cfg(target_os = "macos")]
#[test]
fn a_channel_that_the_process_ends_before_its_first_reply_closes_at_once() {
    let counts = Arc::new(Counts::default());
    let shared = Arc::clone(&counts);
    let mut config = HostConfig::new("fake-gpu-process".into());
    config.deadline = Duration::from_secs(10);
    config.launcher = Launcher::Thread(Arc::new(move |control| {
        fake_process(&control, Behavior::EndChannel, &shared);
    }));
    let host = GpuHost::new(config);
    let mut page = Channel::new(&host);
    let start = Instant::now();
    let result = page.create_context(ContextAttributes::default(), 4, 4);
    let waited = start.elapsed();
    assert!(matches!(result, Err(HostError::ProcessEnded)), "{result:?}");
    assert!(waited < Duration::from_secs(3), "{waited:?}");
    assert_eq!(host.process_ends(), 1);
}

#[test]
fn a_process_that_is_not_ready_turns_webgl_off() {
    let (host, _) = host(Behavior::NotReady);
    let error = host.ready().expect_err("not ready");
    let text = error.to_string();
    assert!(text.contains("fake-gpu-process"), "{text}");
    assert!(text.contains("before Ready"), "{text}");
    assert!(host.disabled().is_some());
    let mut page = Channel::new(&host);
    assert!(matches!(
        page.create_context(ContextAttributes::default(), 4, 4),
        Err(HostError::Disabled(_))
    ));
}

#[test]
fn another_build_is_refused() {
    let (host, _) = host(Behavior::OtherBuild);
    let text = host.ready().expect_err("another build").to_string();
    assert!(text.contains("different build"), "{text}");
}

/// A message must come as a whole within a second: a byte now and then does not hold the page.
#[test]
fn a_message_that_comes_slowly_ends_the_process() {
    for wait in [true, false] {
        let (host, _) = host(Behavior::SlowPresent);
        let mut page = Channel::new(&host);
        let ctx = context(&mut page);
        let sequence = page.present(ctx).expect("a present");
        let started = Instant::now();
        if wait {
            assert!(page.wait_presented(ctx, sequence).is_err());
        } else {
            while lost(&page.poll()).is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        // The answer has 20 bytes: 4 s.
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(host.process_ends(), 1);
    }
}

/// A process that sends events without an end holds the page neither for long nor with much
/// memory.
#[test]
fn a_flood_of_events_ends_the_process() {
    let (host, _) = host(Behavior::FloodOnPresent);
    let mut page = Channel::new(&host);
    let ctx = context(&mut page);
    let sequence = page.present(ctx).expect("a present");
    let started = Instant::now();
    assert!(page.wait_presented(ctx, sequence).is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(host.process_ends(), 1);
    // About 100 bytes for each event of 16 MiB.
    let events = page.take_events();
    assert!(events.len() < 400_000, "{}", events.len());
    assert_eq!(lost(&events), [(ctx, Loss::ProcessEnded)]);
}

#[test]
fn a_malformed_reply_ends_the_process() {
    let (host, _) = host(Behavior::Malformed);
    let mut page = Channel::new(&host);
    let ctx = context(&mut page);
    record(&mut page, ctx);
    let sequence = page.flush().expect("a flush").expect("records");
    assert!(page.wait_completed(sequence).is_err());
    assert_eq!(lost(&page.take_events()), [(ctx, Loss::ProcessEnded)]);
    assert_eq!(host.process_ends(), 1);
}

#[test]
fn records_go_in_the_flushes_and_large_data_in_the_transfer_area() {
    let (host, _) = host(Behavior::Normal);
    let mut page = Channel::new(&host);
    let ctx = context(&mut page);
    // More records than one command buffer holds: the channel flushes by
    // itself.
    let data = vec![1u8; 60 << 10];
    for _ in 0..40 {
        page.record(
            ctx,
            &Command::CompileShader {
                shader: 1,
                source: crate::Data::Inline(&data),
            },
        )
        .expect("a record");
    }
    // (On macOS the last records may be sent already.)
    page.flush().expect("a flush");
    let last = page.last_flush().expect("a sequence number");
    page.wait_completed(last).expect("completed");
    let flushes = page
        .take_events()
        .iter()
        .filter(|e| matches!(e, Event::Completed { .. }))
        .count();
    assert!(flushes >= 3, "full buffers were flushed: {flushes}");
    // Transfer data: grows the area, reuses it after the flushes ran.
    let big = vec![2u8; 3 << 20];
    let first = page.transfer(&big).expect("transfer");
    assert_eq!(
        first,
        crate::Data::Transfer {
            offset: 0,
            len: 3 << 20
        }
    );
    let second = page.transfer(&big).expect("transfer");
    assert_eq!(
        second,
        crate::Data::Transfer {
            offset: 0,
            len: 3 << 20
        },
        "the area of 4 MiB was full, so it starts again"
    );
    let small = page.transfer(&[3u8; 5]).expect("transfer");
    assert_eq!(
        small,
        crate::Data::Transfer {
            offset: 3 << 20,
            len: 5
        }
    );
    assert!(page.transfer(&vec![0u8; (64 << 20) + 1]).is_err());
}

#[test]
fn dropping_the_host_ends_its_process() {
    let (host, counts) = host(Behavior::Normal);
    let mut page = Channel::new(&host);
    context(&mut page);
    drop(page);
    drop(host);
    wait_until(|| counts.ended.load(Ordering::SeqCst) == 1);
}

#[test]
fn records_for_a_lost_context_are_dropped() {
    let (host, _) = host(Behavior::Normal);
    let mut page = Channel::new(&host);
    assert!(page.record(9, &Command::Clear { mask: 0x4000 }).is_ok());
    assert!(page.flush().expect("nothing").is_none());
    assert!(matches!(page.present(9), Err(HostError::NoContext(9))));
    for (width, height) in [(0, 4), (4, 16385)] {
        assert!(matches!(
            page.create_context(ContextAttributes::default(), width, height),
            Err(HostError::Protocol(_))
        ));
    }
}

/// Polls until a context is lost (at most 5 s); gives the events.
fn poll_until_lost(channel: &mut Channel) -> Vec<Event> {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let events = channel.poll();
        if !lost(&events).is_empty() {
            return events;
        }
        assert!(Instant::now() < until, "no context was lost");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Waits up to 5 s for `done`.
fn wait_until(done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < until, "the condition did not come");
        std::thread::sleep(Duration::from_millis(5));
    }
}
