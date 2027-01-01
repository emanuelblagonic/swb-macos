//! A live audio stream does not stutter (M16 step 2a, ADR 0047 "Implementation
//! notes (M16 step 2a)"): a station sends 33 s of audio at once and then one
//! block at a time, and a read of the byte source at the live edge waits for
//! the next block. Without a bound of the audio backlog the demux thread had
//! read all of the burst into the backlog by then, and while it waited
//! nothing moved audio from the backlog into the 1 s ring: 1 s of sound, 1 s
//! of silence. The tests use a byte source that gives the burst and then
//! waits at a gate, and an external consumer of the ring (the audio mixer's
//! way).
#![cfg(feature = "ffmpeg")]

mod common;

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::driver::{HANG, TestWaker, options, play_virtual, wait_until};
use common::fixture_bytes;
use common::gate::Gate;
use swb_media::pipeline::{AudioOutput, Pipeline, Report, SourceOpener};
use swb_media::{ByteSource, SampleRing};

/// `fixtures/media/mp3-long.mp3` (10 s, 48 kbit/s) four times: 40 s.
fn mp3_40s() -> Arc<[u8]> {
    fixture_bytes("mp3-long.mp3").repeat(4).into()
}

/// A stream (no size, no seek) that gives `burst` bytes at once and then
/// waits at the gate (a cancelled gate fails the waiting read: the pipeline
/// closes). With `probe` it tells whether its next reads would wait
/// ([`ByteSource::ready_probe`], as the network source does).
struct ProbedStream {
    data: Arc<[u8]>,
    pos: Arc<AtomicUsize>,
    burst: usize,
    gate: Arc<Gate>,
    probe: bool,
}

impl ByteSource for ProbedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.pos.load(Ordering::SeqCst);
        if pos >= self.burst {
            self.gate.pass()?;
            self.burst = self.data.len();
        }
        let rest = self.data.get(pos..self.burst).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos.fetch_add(n, Ordering::SeqCst);
        Ok(n)
    }

    fn seek(&mut self, _pos: u64) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "a stream"))
    }

    fn size(&mut self) -> Option<u64> {
        None
    }

    fn ready_probe(&self, min_bytes: usize) -> Option<swb_media::ReadyProbe> {
        if !self.probe {
            return None;
        }
        let (pos, gate, burst) = (Arc::clone(&self.pos), Arc::clone(&self.gate), self.burst);
        Some(Arc::new(move || {
            gate.is_open() || burst.saturating_sub(pos.load(Ordering::SeqCst)) >= min_bytes
        }))
    }
}

/// An opener of the 40 s stream ([`mp3_40s`]) that gives its first
/// `burst_seconds` at once and then waits at the gate; the gate is cancelled
/// when the pipeline cancels the source.
fn burst_opener(gate: &Arc<Gate>, burst_seconds: usize, probe: bool) -> SourceOpener {
    let data = mp3_40s();
    let burst = data.len() * burst_seconds / 40;
    let (open_gate, cancel_gate) = (Arc::clone(gate), Arc::clone(gate));
    SourceOpener::new(
        move || {
            Ok(Box::new(ProbedStream {
                data: Arc::clone(&data),
                pos: Arc::default(),
                burst,
                gate: Arc::clone(&open_gate),
                probe,
            }) as Box<dyn ByteSource>)
        },
        Some(Arc::new(move || cancel_gate.cancel())),
    )
}

/// Takes `seconds` of audio out of `ring` as the audio mixer does, as fast
/// as it comes; fails when the ring stays empty for 2 s. Returns the frames.
fn consume(ring: &SampleRing, seconds: u64, gate: &Gate) -> u64 {
    let target = seconds * 48_000;
    let mut buf = vec![0f32; 2 * 4_800];
    let mut taken = 0;
    let mut last_data = Instant::now();
    while taken < target {
        let n = ring.pop(&mut buf) as u64;
        if n > 0 {
            taken += n;
            last_data = Instant::now();
        } else {
            assert!(
                last_data.elapsed() < Duration::from_secs(2),
                "the ring stays empty after {} ms of audio: the read of the byte source \
                 waits at the live edge (gate reached: {}) and nothing refills the ring",
                taken * 1000 / 48_000,
                gate.reached()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    taken
}

/// The cause of the stutter: with the burst read and the source waiting, the
/// ring is refilled from the backlog. The thread waits for room in the ring
/// when the backlog holds 2 s, so it does not reach the gate while 8 s of
/// the burst of 33 s are taken out (the ring and the backlog hold 3 s, the
/// demuxer's own buffer a few more). Without the bound the thread has read
/// the whole burst after milliseconds, waits at the gate, and the ring is
/// empty after 1 s.
#[test]
fn the_ring_is_refilled_from_the_backlog_while_the_stream_has_no_data() {
    let gate = Arc::new(Gate::default());
    let waker = Arc::new(TestWaker::default());
    // The stream gives 33 s of the 40 s at once.
    let mut p = Pipeline::open(burst_opener(&gate, 33, false), options(&waker));
    p.set_output(AudioOutput::External);
    wait_until("the ring", || p.samples().is_some());
    let ring = p.samples().expect("an audio track");
    wait_until("the ring is full", || ring.free() == 0);
    let taken = consume(&ring, 8, &gate);
    assert!(taken >= 8 * 48_000);
    assert!(
        !gate.reached(),
        "the thread read to the live edge while 8 s of audio were taken out"
    );
    // The station's next blocks come: the audio goes on to the end of the
    // 40 s (the last frames of the decoder's delay aside).
    gate.open();
    let started = Instant::now();
    let more = consume(&ring, 6, &gate);
    assert!(more >= 6 * 48_000);
    assert!(started.elapsed() < HANG);
}

/// M16 step 2e: a stream that stops while the backlog holds packets. The
/// demux thread must decode the backlog into the ring before it blocks in a
/// read that waits: of an 8 s burst the ring and the backlog hold the last 3
/// s when the thread reaches the end of the bytes, and without the probe the
/// ring was empty after 1 more second (6 s taken). With it all of the burst
/// but the last few KiB (the bytes that the probe holds back: fewer than the
/// 4 KiB of a read, 0.7 s of this 48 kbit/s stream) comes out while the gate
/// stays shut.
#[test]
fn the_backlog_is_decoded_before_a_read_that_would_wait() {
    let gate = Arc::new(Gate::default());
    let waker = Arc::new(TestWaker::default());
    let mut p = Pipeline::open(burst_opener(&gate, 8, true), options(&waker));
    p.set_output(AudioOutput::External);
    wait_until("the ring", || p.samples().is_some());
    let ring = p.samples().expect("an audio track");
    wait_until("the ring is full", || ring.free() == 0);
    // 7 s of the 8 s burst, with the gate shut.
    let taken = consume(&ring, 7, &gate);
    assert!(taken >= 7 * 48_000);
    assert!(!gate.is_open());
    // The stream's next bytes: the audio goes on.
    gate.open();
    let more = consume(&ring, 6, &gate);
    assert!(more >= 6 * 48_000);
    // The thread blocked inside a packet (the demuxer needed more bytes than
    // the probe saw) at most a few times: it is a cost of the end of the
    // bytes, not of each packet.
    let stats = p.stats();
    assert!(
        stats.mid_packet_blocks * 10 <= stats.packet_reads.max(10),
        "{stats:?}"
    );
}

/// The bytes that a [`Tap`] lets through, how far its reads are, and whether it is cancelled.
#[derive(Default)]
struct Allowed {
    state: Mutex<(usize, bool)>,
    cv: Condvar,
    /// The bytes that the reads have taken so far.
    taken: AtomicUsize,
    /// The position of the last read that had to wait.
    waits_at: AtomicUsize,
}

impl Allowed {
    fn allow_to(&self, bytes: usize) {
        self.state.lock().expect("lock").0 = bytes;
        self.cv.notify_all();
    }

    fn cancel(&self) {
        self.state.lock().expect("lock").1 = true;
        self.cv.notify_all();
    }
}

/// A stream whose server sends exactly what the test allows; a read past it
/// waits (in the source, as a read of the network does), and the probe tells so before (without
/// it the thread waits in the read with audio in its backlog, and the ring runs dry early).
struct Tap {
    data: Arc<[u8]>,
    pos: usize,
    allowed: Arc<Allowed>,
}

impl ByteSource for Tap {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let (len, pos) = (self.data.len(), self.pos);
        let guard = self.allowed.state.lock().expect("lock");
        if guard.0.min(len) <= pos {
            self.allowed.waits_at.store(pos, Ordering::SeqCst);
        }
        let guard = self
            .allowed
            .cv
            .wait_while(guard, |(bytes, cancelled)| {
                !*cancelled && (*bytes).min(len) <= pos
            })
            .expect("lock");
        if guard.1 {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "cancelled",
            ));
        }
        let end = guard.0.min(self.data.len());
        drop(guard);
        let rest = self.data.get(self.pos..end).unwrap_or_default();
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n;
        self.allowed.taken.store(self.pos, Ordering::SeqCst);
        Ok(n)
    }

    fn seek(&mut self, _pos: u64) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "a stream"))
    }

    fn size(&mut self) -> Option<u64> {
        None
    }

    fn ready_probe(&self, min_bytes: usize) -> Option<swb_media::ReadyProbe> {
        let allowed = Arc::clone(&self.allowed);
        Some(Arc::new(move || {
            let (bytes, cancelled) = *allowed.state.lock().expect("lock");
            cancelled || bytes.saturating_sub(allowed.taken.load(Ordering::SeqCst)) >= min_bytes
        }))
    }
}

/// M16 step 2e fix round (the resume margin): an underrun that the network
/// causes makes the next resume wait for more audio (the lead doubles:
/// 250 ms, 500 ms, 1 s), so that a server that sends at the bit rate does
/// not run the pipeline dry again at once after a resume. A seek resets it.
/// A server that sends the audio in pieces of 0.3 s is the test: a resume at
/// 250 ms would take the first piece; with 500 ms it takes two, and after
/// the next underrun four.
#[test]
fn an_underrun_that_the_network_caused_raises_the_resume_lead() {
    let data = mp3_40s();
    let per_second = data.len() / 40;
    let allowed = Arc::new(Allowed::default());
    let (open, cancel) = (Arc::clone(&allowed), Arc::clone(&allowed));
    let opener = SourceOpener::new(
        move || {
            Ok(Box::new(Tap {
                data: Arc::clone(&data),
                pos: 0,
                allowed: Arc::clone(&open),
            }) as Box<dyn ByteSource>)
        },
        Some(Arc::new(move || cancel.cancel())),
    );
    let waker = Arc::new(TestWaker::default());
    let mut o = options(&waker);
    // The run fails when its threads make no progress for the limit: long enough for a busy
    // machine. Each piece waits for it once in real time.
    o.stall_limit = Duration::from_secs(1);
    let mut p = Pipeline::open(opener, o);
    assert_eq!(p.resume_lead_us(), 250_000);
    let mut total = 4 * per_second;
    allowed.allow_to(total);
    let mut now = 0;
    let mut piece = |p: &mut Pipeline, seconds: f64| {
        total += (seconds * per_second as f64) as usize;
        allowed.allow_to(total);
        // The thread has decoded the piece and waits for the next one, or
        // its ring is full. (A thread that is still in the read of the piece
        // looks starved, and the driver would stop at once.)
        wait_until("the piece is decoded", || {
            allowed.waits_at.load(Ordering::SeqCst) >= total
                || p.samples().is_some_and(|ring| ring.free() == 0)
        });
        let played = play_virtual(p, &waker, now, i64::MAX);
        now = played.now;
        let count = |f: fn(&Report) -> bool| played.reports.iter().filter(|r| f(r)).count();
        (
            count(|r| matches!(r, Report::Resumed { .. })),
            count(|r| matches!(r, Report::Underrun { .. })),
        )
    };
    // The first 4 s play, then the data ends: an underrun, with the network
    // as the cause.
    let (resumed, underruns) = piece(&mut p, 0.0);
    assert_eq!((resumed, underruns), (0, 1));
    assert_eq!(p.resume_lead_us(), 500_000);
    // 0.3 s are not 0.5 s: no resume. 0.35 s more are: it resumes, plays
    // them and runs dry again (the second underrun of the network).
    assert_eq!(piece(&mut p, 0.3), (0, 0));
    assert_eq!(piece(&mut p, 0.35), (1, 1));
    assert_eq!(p.resume_lead_us(), 1_000_000);
    // Now 0.6 s are not 1 s, and 0.6 s more are.
    assert_eq!(piece(&mut p, 0.6), (0, 0));
    assert_eq!(piece(&mut p, 0.6), (1, 1));
    assert_eq!(p.resume_lead_us(), 1_000_000);
    // A seek resets the lead at once.
    p.seek(0);
    assert_eq!(p.resume_lead_us(), 250_000);
}
