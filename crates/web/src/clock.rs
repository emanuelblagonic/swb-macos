//! The page clock (ADR 0028 section 7, "Clocks") and the time of a
//! document (High Resolution Time, <https://w3c.github.io/hr-time/>).
//!
//! A [`PageClock`] belongs to a page and outlives its documents. It counts
//! page time in milliseconds from its creation, in one of two modes:
//!
//! - real time: page time is the time since the clock was created;
//! - virtual time: page time stands still until the event loop moves it
//!   to the next task ([`PageClock::advance_to`]), when no task is due and
//!   no request is pending. Tests and comparisons then do not wait for
//!   timers, and their results do not depend on the speed of the machine.
//!
//! The clock maps page time to wall time from a start time: the system
//! time at creation, or a fixed time (`swb --now`). `Date.now()` is the
//! wall time of the current page time, except in real time from the
//! system time: there it is the system time, which also counts the time
//! that the machine was suspended (page time does not).
//!
//! A document's time origin is the page time when its runtime was created
//! ([`DocumentClock`]); `performance.now()`, `performance.timeOrigin` and
//! `Event.timeStamp` count from it, coarsened to 0.1 ms as Chromium does for
//! documents that are not cross-origin isolated (measured: the smallest
//! step of `performance.now()` is 0.1 ms).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How a page clock advances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockMode {
    /// Page time is real time.
    Real,
    /// Page time moves only when the event loop moves it.
    Virtual,
}

/// The clock of a page (shared by its documents; cloning shares it).
#[derive(Clone, Debug)]
pub struct PageClock(Rc<ClockState>);

#[derive(Debug)]
struct ClockState {
    mode: ClockMode,
    /// The wall time of page time 0, in milliseconds since the epoch.
    start_wall: f64,
    /// True if `start_wall` is a fixed time, not the system time.
    fixed_start: bool,
    /// The real time of page time 0.
    start: Instant,
    /// The page time in virtual mode.
    virtual_now: Cell<f64>,
    /// The work of the scripts, in steps of the interpreter's countdown
    /// (`swb_js::Runtime::set_work_meter`); all runtimes of the page add to it.
    work: Arc<AtomicU64>,
    /// The steps of `work` that `virtual_now` already includes.
    work_seen: Cell<u64>,
    /// `virtual_now` as the bits of an `f64`, for other threads (the
    /// source of the cookie jar's time, [`PageClock::unix_source`]).
    virtual_shared: Arc<AtomicU64>,
    /// The local time zone of the scripts, if set
    /// ([`PageClock::set_time_zone`]); else the system's zone.
    time_zone: RefCell<Option<swb_js::TimeZone>>,
}

/// What makes a clock with the page time of another one on another thread
/// ([`PageClock::seed`], ADR 0057 section 5): plain data.
#[derive(Clone, Debug)]
pub struct ClockSeed {
    mode: ClockMode,
    start_wall: f64,
    fixed_start: bool,
    start: Instant,
    /// The page time in virtual mode when the seed was taken.
    virtual_now: f64,
    time_zone: Option<swb_js::TimeZone>,
}

impl ClockSeed {
    /// True for the clock of a page in virtual time.
    pub fn is_virtual(&self) -> bool {
        self.mode == ClockMode::Virtual
    }

    /// The page time in milliseconds: now, or in virtual time when the seed was taken.
    pub fn page_time(&self) -> f64 {
        match self.mode {
            ClockMode::Real => self.start.elapsed().as_secs_f64() * 1000.0,
            ClockMode::Virtual => self.virtual_now,
        }
    }
}

/// The page time that one step of the interpreter's countdown takes in
/// virtual time: 5 ns. A step of the fastest loop takes about 12 ns in swb's
/// release build and a step of a loop that calls functions or fills arrays 50
/// ns and more, so the model is of a faster engine, as Chromium's: with it a
/// terrain chunk of the strategy game (2 million steps, 0.65 s in swb) takes
/// 10 ms of page time, above the 6 ms that its loop allows for a frame, so
/// one chunk a frame, as in Chromium. It is a model, not a measure: a script
/// that waits "until N ms have passed" ends after about N / 5 ns steps in
/// every run, whatever the machine. The value was chosen with `compare --js`
/// of the two games (ADR 0028 section 7): with 10 ns the loading of the racing
/// game ends inside the 1.5 s of page time that the comparison lets pass after
/// the load, with 20 ns it does not.
pub(crate) const WORK_STEP_MS: f64 = 5e-6;

/// The largest time value of ECMAScript (§21.4.1.22, `TimeClip`), in
/// milliseconds since the epoch.
const MAX_TIME_MS: f64 = 8.64e15;

impl PageClock {
    /// A clock in `mode` whose page time 0 is `start` (milliseconds since
    /// the epoch), or the system time now.
    pub fn new(mode: ClockMode, start: Option<f64>) -> PageClock {
        let start = start.filter(|t| t.is_finite() && t.abs() <= MAX_TIME_MS);
        PageClock::from_seed(ClockSeed {
            mode,
            start_wall: start.unwrap_or_else(system_time_ms),
            fixed_start: start.is_some(),
            start: Instant::now(),
            virtual_now: 0.0,
            time_zone: None,
        })
    }

    /// The seed of a clock for another thread, with the page time now. In real time the
    /// two clocks show the same time from then on. In virtual time the new clock starts at
    /// the time of the seed and then moves only with the work of its own scripts and its
    /// own jumps.
    pub fn seed(&self) -> ClockSeed {
        let state = &self.0;
        ClockSeed {
            mode: state.mode,
            start_wall: state.start_wall,
            fixed_start: state.fixed_start,
            start: state.start,
            virtual_now: if self.is_virtual() { self.now() } else { 0.0 },
            time_zone: self.time_zone(),
        }
    }

    /// A clock from the seed of another one.
    pub fn from_seed(seed: ClockSeed) -> PageClock {
        PageClock(Rc::new(ClockState {
            mode: seed.mode,
            start_wall: seed.start_wall,
            fixed_start: seed.fixed_start,
            start: seed.start,
            virtual_now: Cell::new(seed.virtual_now),
            work: Arc::default(),
            work_seen: Cell::new(0),
            virtual_shared: Arc::new(AtomicU64::new(seed.virtual_now.to_bits())),
            time_zone: RefCell::new(seed.time_zone),
        }))
    }

    /// A real-time clock that starts at the system time.
    pub fn real() -> PageClock {
        PageClock::new(ClockMode::Real, None)
    }

    /// Sets the local time zone (of `Date` and `Intl`) of the scripts whose
    /// runtimes start after the call, instead of the system's zone. Tests
    /// and comparisons with Chromium use it so that their results do not
    /// depend on the machine's zone.
    pub fn set_time_zone(&self, zone: swb_js::TimeZone) {
        *self.0.time_zone.borrow_mut() = Some(zone);
    }

    /// The time zone that [`PageClock::set_time_zone`] set, if any.
    pub fn time_zone(&self) -> Option<swb_js::TimeZone> {
        self.0.time_zone.borrow().clone()
    }

    /// The mode.
    pub fn mode(&self) -> ClockMode {
        self.0.mode
    }

    /// True in virtual time.
    pub fn is_virtual(&self) -> bool {
        self.0.mode == ClockMode::Virtual
    }

    /// The page time in milliseconds. In virtual time it includes the work
    /// that the scripts did since the last call ([`WORK_STEP_MS`] per step).
    pub fn now(&self) -> f64 {
        match self.0.mode {
            ClockMode::Real => self.0.start.elapsed().as_secs_f64() * 1000.0,
            ClockMode::Virtual => {
                self.take_work();
                self.0.virtual_now.get()
            }
        }
    }

    /// The meter that the scripts' runtimes add their work to
    /// (`swb_js::Runtime::set_work_meter`). Only a virtual clock reads it.
    pub fn work_meter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.0.work)
    }

    /// Moves the virtual time on by the work that the meter counted since
    /// the last call. The time stays finite and monotonic: the product of a
    /// counter and a constant, added to a finite time, is capped at
    /// [`MAX_TIME_MS`].
    fn take_work(&self) {
        let state = &self.0;
        let total = state.work.load(Ordering::Relaxed);
        let seen = state.work_seen.replace(total);
        let steps = total.saturating_sub(seen);
        if steps > 0 {
            let moved = (state.virtual_now.get() + steps as f64 * WORK_STEP_MS).min(MAX_TIME_MS);
            self.set_virtual(moved);
        }
    }

    /// Sets the virtual time and publishes it to the other threads.
    fn set_virtual(&self, time: f64) {
        self.0.virtual_now.set(time);
        self.0
            .virtual_shared
            .store(time.to_bits(), Ordering::Relaxed);
    }

    /// The wall time now, in milliseconds since the epoch (`Date.now()`).
    pub fn wall_now(&self) -> f64 {
        if self.0.mode == ClockMode::Real && !self.0.fixed_start {
            return system_time_ms();
        }
        self.0.start_wall + self.now()
    }

    /// The wall time of page time 0, in milliseconds since the epoch.
    pub fn start_wall(&self) -> f64 {
        self.0.start_wall
    }

    /// In virtual time, moves the page time forward to `time` (never
    /// back); in real time, does nothing.
    pub fn advance_to(&self, time: f64) {
        if self.0.mode == ClockMode::Virtual {
            self.take_work();
            if time > self.0.virtual_now.get() {
                self.set_virtual(time);
            }
        }
    }

    /// A source of the wall time in whole seconds since the epoch that
    /// other threads can read (the network threads' cookie checks), or
    /// `None` for a real-time clock from the system time (the system time
    /// is then what every thread reads anyway).
    pub fn unix_source(&self) -> Option<Arc<dyn Fn() -> i64 + Send + Sync>> {
        let state = &self.0;
        let start_wall = state.start_wall;
        let seconds = |ms: f64| (ms / 1000.0).floor() as i64;
        match state.mode {
            ClockMode::Real if !state.fixed_start => None,
            ClockMode::Real => {
                let start = state.start;
                Some(Arc::new(move || {
                    seconds(start_wall + start.elapsed().as_secs_f64() * 1000.0)
                }))
            }
            ClockMode::Virtual => {
                let shared = Arc::clone(&state.virtual_shared);
                Some(Arc::new(move || {
                    seconds(start_wall + f64::from_bits(shared.load(Ordering::Relaxed)))
                }))
            }
        }
    }

    /// The real time at which page time reaches `time`: in real time the
    /// instant, in virtual time now (the event loop moves the clock
    /// itself).
    pub fn instant_of(&self, time: f64) -> Instant {
        match self.0.mode {
            ClockMode::Real => {
                let ms = (time - self.now()).max(0.0);
                let wait = Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX);
                Instant::now().checked_add(wait).unwrap_or_else(far_future)
            }
            ClockMode::Virtual => Instant::now(),
        }
    }
}

impl Default for PageClock {
    fn default() -> PageClock {
        PageClock::real()
    }
}

/// An instant far enough away to stand for "never".
fn far_future() -> Instant {
    let now = Instant::now();
    now.checked_add(Duration::from_hours(24 * 365))
        .unwrap_or(now)
}

/// The system time in milliseconds since the epoch (0 before it).
fn system_time_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// Coarsens a time for scripts (0.1 ms steps, rounded down).
fn coarsen(ms: f64) -> f64 {
    (ms * 10.0).floor() / 10.0
}

/// The time of a document: the page clock and the document's time origin.
#[derive(Clone, Debug, Default)]
pub(crate) struct DocumentClock {
    pub(crate) page: PageClock,
    /// The page time of the time origin.
    origin: f64,
}

impl DocumentClock {
    /// The clock of a document whose time origin is now.
    pub(crate) fn new(page: PageClock) -> DocumentClock {
        let origin = page.now();
        DocumentClock { page, origin }
    }

    /// `performance.now()`: the coarsened time since the time origin (HR
    /// Time "current high resolution time").
    pub(crate) fn now(&self) -> f64 {
        self.at(self.page.now())
    }

    /// The `performance.now()` value of the page time `time`.
    pub(crate) fn at(&self, time: f64) -> f64 {
        coarsen((time - self.origin).max(0.0))
    }

    /// `performance.timeOrigin`: the wall time of the time origin.
    pub(crate) fn time_origin(&self) -> f64 {
        coarsen(self.page.start_wall() + self.origin)
    }

    /// The page time now, unrounded.
    pub(crate) fn page_now(&self) -> f64 {
        self.page.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_time_moves_only_forward_and_only_when_told() {
        let clock = PageClock::new(ClockMode::Virtual, Some(1_000_000.0));
        assert_eq!(clock.now(), 0.0);
        assert_eq!(clock.wall_now(), 1_000_000.0);
        clock.advance_to(25.5);
        clock.advance_to(10.0);
        assert_eq!(clock.now(), 25.5);
        let document = DocumentClock::new(clock.clone());
        clock.advance_to(30.04);
        assert_eq!(document.now(), 4.5);
        assert_eq!(document.time_origin(), 1_000_025.5);
    }

    #[test]
    fn virtual_time_moves_with_the_work_of_the_scripts() {
        let clock = PageClock::new(ClockMode::Virtual, Some(0.0));
        let meter = clock.work_meter();
        assert_eq!(clock.now(), 0.0);
        // 200,000 steps of 5 ns are 1 ms.
        meter.fetch_add(200_000, Ordering::Relaxed);
        assert!((clock.now() - 1.0).abs() < 1e-9);
        // The time never goes back, and a jump to a later time still works.
        clock.advance_to(0.5);
        assert!((clock.now() - 1.0).abs() < 1e-9);
        clock.advance_to(10.0);
        assert_eq!(clock.now(), 10.0);
        // Work adds to the time of the jump.
        meter.fetch_add(20_000, Ordering::Relaxed);
        assert!((clock.now() - 10.1).abs() < 1e-9);
        // The work of a runaway script keeps the time within the dates' limit: a time
        // near it, plus the work of 2^40 steps (5.5e6 ms), stays at it. Even the largest
        // meter (2^64 steps, 9e13 ms) cannot pass it from 0, so the cap is for the jumps.
        clock.advance_to(MAX_TIME_MS - 1.0);
        meter.fetch_add(1 << 40, Ordering::Relaxed);
        assert_eq!(clock.now(), MAX_TIME_MS);
        meter.fetch_add(u64::MAX / 2, Ordering::Relaxed);
        assert_eq!(clock.now(), MAX_TIME_MS);
        // A real-time clock ignores the meter.
        let real = PageClock::real();
        real.work_meter().fetch_add(1 << 40, Ordering::Relaxed);
        assert!(real.now() < 1e6);
    }

    #[test]
    fn a_seed_makes_a_clock_with_the_same_time_on_another_thread() {
        let zone = swb_js::TimeZone::from_spec("Europe/Zagreb");
        let clock = PageClock::new(ClockMode::Virtual, Some(1_000_000.0));
        if let Ok(zone) = zone {
            clock.set_time_zone(zone);
        }
        clock.advance_to(20.0);
        clock.work_meter().fetch_add(200_000, Ordering::Relaxed);
        let seed = clock.seed();
        assert!(seed.is_virtual());
        assert_eq!(seed.page_time(), 21.0);
        let (zone, times) = std::thread::spawn(move || {
            let other = PageClock::from_seed(seed);
            let start = (other.now(), other.wall_now(), other.mode());
            other.work_meter().fetch_add(400_000, Ordering::Relaxed);
            (format!("{:?}", other.time_zone()), (start, other.now()))
        })
        .join()
        .unwrap();
        assert_eq!(zone, format!("{:?}", clock.time_zone()));
        assert_eq!(times, ((21.0, 1_000_021.0, ClockMode::Virtual), 23.0));
        // The time and the work of one do not move the other.
        assert_eq!(clock.now(), 21.0);
        let other = PageClock::from_seed(clock.seed());
        clock.advance_to(30.0);
        assert_eq!(other.now(), 21.0);
        // In real time both count from the same instant, also with a fixed start.
        for start in [None, Some(7_000_000.0)] {
            let real = PageClock::new(ClockMode::Real, start);
            let seed = real.seed();
            let before = real.now();
            let (other, wall) = std::thread::spawn(move || {
                let clock = PageClock::from_seed(seed);
                (clock.now(), clock.wall_now())
            })
            .join()
            .unwrap();
            assert!(before <= other && other <= real.now());
            assert!(wall <= real.wall_now());
            assert_eq!(real.unix_source().is_some(), start.is_some());
        }
    }

    #[test]
    fn the_unix_source_follows_the_page_time() {
        let clock = PageClock::new(ClockMode::Virtual, Some(5_000_000.0));
        let source = clock.unix_source().expect("a virtual clock has a source");
        assert_eq!(source(), 5000);
        clock.advance_to(2500.0);
        assert_eq!(source(), 5002);
        assert!(PageClock::real().unix_source().is_none());
        let fixed = PageClock::new(ClockMode::Real, Some(7_000_000.0));
        let source = fixed.unix_source().expect("a fixed start has a source");
        assert_eq!(source(), 7000);
    }

    #[test]
    fn real_time_ignores_advances_and_bad_start_times() {
        let clock = PageClock::new(ClockMode::Real, Some(f64::NAN));
        clock.advance_to(1e9);
        assert!(clock.now() < 1e6);
        assert!(clock.start_wall() > 1.5e12);
        assert!(clock.instant_of(clock.now() + 50.0) > Instant::now());
        assert_eq!(coarsen(12.3456), 12.3);
    }
}
