//! The bound of the CPU time of a test's script, for the common modules of the tests of
//! `swb-engine` and `swb-web` (which includes this file).

use std::time::Duration;

/// The CPU time that one script of a test, or the scripts of a page's load, may use. The
/// browser's limit counts real time and the tests lift it; a script of the tests that needs
/// more shows work that grew.
pub(crate) const SCRIPT_CPU_TIME: Duration = Duration::from_secs(10);

/// The CPU time that this thread has used (accurate to a tick of the scheduler, 1 to 4 ms), for
/// a bound of the work that a test does on its thread. Real time would also count the time in
/// which other programs had the CPU.
#[cfg(not(target_os = "macos"))]
pub(crate) fn cpu_time() -> Duration {
    let text = std::fs::read_to_string("/proc/thread-self/schedstat")
        .expect("the tests run on Linux with scheduler statistics");
    let numbers: Vec<u64> = text
        .split_whitespace()
        .map(|n| n.parse().expect("schedstat has numbers"))
        .collect();
    // The time on a CPU (0 in the first moments of a thread), the time in the queue, and how often
    // the thread got a CPU.
    let &[time, _, turns] = &numbers[..] else {
        panic!("schedstat has three numbers: {text}");
    };
    assert!(turns > 0, "the kernel has no scheduler statistics");
    Duration::from_nanos(time)
}

/// [`cpu_time`] on macOS: the clock of the thread.
#[cfg(target_os = "macos")]
pub(crate) fn cpu_time() -> Duration {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::new(
        time.tv_sec.unsigned_abs(),
        u32::try_from(time.tv_nsec).expect("less than a second"),
    )
}
