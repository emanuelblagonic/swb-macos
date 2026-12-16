//! The cost of a new script runtime: time, heap and resident memory.
//!
//! ```text
//! cargo run --release -p swb-web --example runtime_cost page
//! cargo run --release -p swb-web --example runtime_cost worker
//! ```
//!
//! One kind per process: the memory that the first kind gave back would hide
//! what the second one needs.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "a measuring program"
)]

use std::time::Instant;

use swb_web::{ClockMode, PageClock, ScriptRuntime, Serialized, WorkerError, WorkerOwner};

/// An owner that drops what the worker gives.
struct Nobody;

impl WorkerOwner for Nobody {
    fn message(&mut self, _message: Serialized) {}

    fn error(&mut self, _error: WorkerError) {}
}

/// The runtimes that are alive at the same time.
const COUNT: usize = 200;

/// The resident memory of the process in bytes (Linux; 0 elsewhere).
fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kib = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<usize>().ok());
    kib.unwrap_or(0) << 10
}

fn measure(kind: &str, make: impl Fn() -> ScriptRuntime) {
    // The first one pays for the pages of the program.
    drop(make());
    let before = resident();
    let mut times = Vec::with_capacity(COUNT);
    let mut alive = Vec::with_capacity(COUNT);
    for _ in 0..COUNT {
        let start = Instant::now();
        alive.push(make());
        times.push(start.elapsed());
    }
    let each = resident().saturating_sub(before) / COUNT;
    times.sort();
    println!(
        "{kind}: median {:.3} ms, fastest {:.3} ms; heap {} KiB, resident {} KiB",
        times[COUNT / 2].as_secs_f64() * 1e3,
        times[0].as_secs_f64() * 1e3,
        alive[0].heap_size() >> 10,
        each >> 10
    );
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("page") => measure("page", || {
            ScriptRuntime::new(PageClock::new(ClockMode::Real, None)).unwrap()
        }),
        Some("worker") => measure("worker", || {
            let clock = PageClock::new(ClockMode::Real, None);
            ScriptRuntime::for_worker(clock, "", Box::new(Nobody)).unwrap()
        }),
        _ => println!("usage: runtime_cost page|worker"),
    }
}
