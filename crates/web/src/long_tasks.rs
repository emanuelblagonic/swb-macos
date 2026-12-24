//! The real time that long tasks used (ADR 0028 section 16, "The budget of long tasks").
//!
//! By default the time only adds up. A browser window can let it fall again while real time
//! passes: a page that stays open for hours and has a long task now and then is not one that
//! keeps the browser busy.

use std::time::{Duration, Instant};

/// How long ago a task that reached the time limit must be, to be forgotten, when the time of
/// long tasks falls again.
pub(crate) const TIMEOUT_MEMORY: Duration = Duration::from_secs(60);

/// A sum of the time of long tasks.
#[derive(Clone, Copy, Debug)]
pub struct LongTaskTime {
    /// The sum at the time `at`.
    time: Duration,
    at: Instant,
    /// The part of the real time by which the sum falls; 0: it never falls.
    refill: f64,
}

impl Default for LongTaskTime {
    fn default() -> LongTaskTime {
        LongTaskTime::new(0.0)
    }
}

impl LongTaskTime {
    /// No time yet. The sum falls by `refill` seconds in each second, 0 for a sum that never
    /// falls.
    pub fn new(refill: f64) -> LongTaskTime {
        LongTaskTime {
            time: Duration::ZERO,
            at: Instant::now(),
            refill: if refill.is_finite() {
                refill.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }

    /// True if the sum falls while time passes.
    pub(crate) fn falls(&self) -> bool {
        self.refill > 0.0
    }

    /// The sum now.
    pub fn get(&self) -> Duration {
        if self.falls() {
            self.at_time(Instant::now())
        } else {
            self.time
        }
    }

    fn at_time(&self, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.at);
        self.time.saturating_sub(passed.mul_f64(self.refill))
    }

    /// Adds the time `time` of a task that has ended just now.
    pub fn add(&mut self, time: Duration) {
        if self.falls() {
            let now = Instant::now();
            self.time = self.at_time(now);
            self.at = now;
        }
        self.time = self.time.saturating_add(time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_falls_only_when_it_may() {
        let start = Instant::now();
        let with = |refill| LongTaskTime {
            time: Duration::from_secs(20),
            at: start,
            ..LongTaskTime::new(refill)
        };
        let after = |sum: LongTaskTime, s| sum.at_time(start + Duration::from_secs(s));
        assert_eq!(after(with(0.0), 3_600), Duration::from_secs(20));
        assert_eq!(after(with(0.5), 10), Duration::from_secs(15));
        assert_eq!(after(with(0.5), 3_600), Duration::ZERO);
        // A value without sense never makes a page free of the budget.
        assert!(!LongTaskTime::new(f64::NAN).falls());
        assert_eq!(after(with(50.0), 10), Duration::from_secs(10));
    }

    #[test]
    fn times_add_up() {
        let mut sum = LongTaskTime::new(0.0);
        sum.add(Duration::from_millis(70));
        sum.add(Duration::from_millis(80));
        assert_eq!(sum.get(), Duration::from_millis(150));
        sum.add(Duration::MAX);
        assert_eq!(sum.get(), Duration::MAX);
    }
}
