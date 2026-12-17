//! The time limit of scripts (ADR 0026 section 9, memo 1.5): a countdown
//! in the VM and the time check that runs when it reaches zero.
//!
//! The interpreter decrements the countdown at backward jumps, function
//! entries (also of accessor calls and deferred calls) and generator
//! resumptions; built-in functions with long loops decrement it once per
//! step ([`Runtime::tick`]). Every loop of a script contains a backward
//! jump or a call, so no script runs without a check. At zero, the check
//! reads the termination request of the host and compares the clock with
//! the deadline; either ends the script with a termination (no handler
//! and no `finally` block runs). Before that it calls the time gate of the
//! host, if there is one ([`Runtime::set_time_gate`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

use crate::error::Termination;
use crate::runtime::Runtime;
use crate::vm::{Vm, VmResult};

/// The countdown steps between two time checks. A check costs one read
/// of an atomic flag and, with a deadline, one read of the clock (about
/// 20 ns); a step of the fastest loop costs about 12 ns. Measured in a
/// release build: the countdown itself costs about 5 % on a loop of
/// integer additions, and intervals from 1,000 to 100,000 make no
/// measurable difference to it; with 10,000, endless loops (also in
/// native loops over holes) end soon after the deadline (the hostile cases
/// of docs/performance.md).
pub(crate) const TIME_CHECK_INTERVAL: u32 = 10_000;

/// The code units that a copy costs as much as one step of the
/// countdown (about 12 ns for a step; a copy of 64 code units takes about
/// 10 to 30 ns).
pub(crate) const UNITS_PER_STEP: usize = 64;

/// The bytes of a buffer that a zero-fill or a copy costs as much as one
/// step (the first write of new memory, with its page faults, runs at
/// about 10 GB/s; a step is about 12 ns).
pub(crate) const BYTES_PER_STEP: usize = 128;

/// A handle that asks a runtime to end its running script. It can be
/// cloned and sent to other threads. A request ends the script that runs
/// at the next time check (or the next script that runs, if none runs);
/// the check clears the request. [`TerminationHandle::terminate_always`]
/// makes a request that stays: each script ends at its first time check.
#[derive(Clone, Debug, Default)]
pub struct TerminationHandle(Arc<AtomicU8>);

/// What the host set for the time check. In a box, because only the check
/// reads it: with one more word in the [`Vm`] itself a loop of calls took 9 %
/// more time (measured).
#[derive(Default)]
pub(crate) struct TimeLimits {
    /// The deadline of the running task.
    pub(crate) deadline: Option<Instant>,
    /// The hook at each time check ([`Runtime::set_time_gate`]).
    pub(crate) gate: Option<Box<dyn Fn()>>,
}

/// The states of a [`TerminationHandle`]: no request, one for the running
/// script, one for every script from now on.
const NO_REQUEST: u8 = 0;
const ONCE: u8 = 1;
const ALWAYS: u8 = 2;

impl TerminationHandle {
    /// Asks the runtime to end its running script.
    pub fn terminate(&self) {
        self.0.fetch_max(ONCE, Ordering::Relaxed);
    }

    /// Asks the runtime to end its running script and every later one: the
    /// host does not use it any more. A short script that reaches no time
    /// check still runs, so the host asks [`TerminationHandle::is_final`]
    /// before it starts one.
    pub fn terminate_always(&self) {
        self.0.store(ALWAYS, Ordering::Relaxed);
    }

    /// Whether a request is pending. (For embedders and tests; the engine
    /// itself does not call it.)
    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::Relaxed) != NO_REQUEST
    }

    /// Whether [`TerminationHandle::terminate_always`] was called.
    pub fn is_final(&self) -> bool {
        self.0.load(Ordering::Relaxed) == ALWAYS
    }

    /// Takes a pending request; one that stays is not cleared.
    fn take(&self) -> bool {
        match self.0.load(Ordering::Relaxed) {
            NO_REQUEST => false,
            ONCE => {
                // It can have become one that stays: then it stays.
                let _ =
                    self.0
                        .compare_exchange(ONCE, NO_REQUEST, Ordering::Relaxed, Ordering::Relaxed);
                true
            }
            _ => true,
        }
    }
}

impl Runtime {
    /// One step of the countdown; at zero, the time check. Built-in
    /// functions call it once per step of a loop whose length a script
    /// controls.
    #[inline]
    pub(crate) fn tick(&mut self) -> VmResult<()> {
        let countdown = self.vm.countdown.get().wrapping_sub(1);
        self.vm.countdown.set(countdown);
        if countdown == 0 {
            return self.check_time();
        }
        Ok(())
    }

    /// `steps` steps of the countdown at once, for a built-in function
    /// that does work in proportion to `steps` in one call (a loop over
    /// the keys of an object). Runs the time check when the countdown is
    /// used up.
    #[inline]
    pub(crate) fn charge(&mut self, steps: usize) -> VmResult<()> {
        Ok(self.vm.charge(steps)?)
    }

    /// The cost of copying or scanning `units` code units: one step per
    /// [`UNITS_PER_STEP`] units. Call it after the work, so that a script
    /// that copies big strings in a loop reaches the check.
    #[inline]
    pub(crate) fn charge_units(&mut self, units: usize) -> VmResult<()> {
        self.charge(units / UNITS_PER_STEP)
    }

    /// The cost of zero-filling or copying `bytes` bytes of a buffer: one
    /// step per [`BYTES_PER_STEP`] bytes. Call it after the work.
    #[inline]
    pub(crate) fn charge_bytes(&mut self, bytes: usize) -> VmResult<()> {
        self.charge(bytes / BYTES_PER_STEP)
    }

    /// The time check: a termination if the host asked for one or the
    /// deadline has passed. Restarts the countdown. Native functions of the
    /// host call it after work that can take long in one call (a style or
    /// layout flush), which the countdown does not see.
    #[cold]
    pub fn check_time(&mut self) -> VmResult<()> {
        Ok(self.vm.check_time()?)
    }
}

impl Vm {
    /// [`Runtime::charge`] on the VM alone, for work inside the heap that
    /// reports its progress (a flatten) while the heap is borrowed.
    #[inline]
    pub(crate) fn charge(&mut self, steps: usize) -> Result<(), Termination> {
        let steps = u32::try_from(steps).unwrap_or(u32::MAX);
        let countdown = self.countdown.get();
        if steps >= countdown {
            // The check counts the steps that the countdown shows; this
            // charge comes on top.
            self.work.fetch_add(u64::from(steps), Ordering::Relaxed);
            return self.check_time();
        }
        self.countdown.set(countdown - steps);
        Ok(())
    }

    /// `steps` steps of the countdown for work behind a shared borrow,
    /// which cannot end the script (the decimal text of a `BigInt` in a
    /// message). The countdown stops at 1, so the next step runs the time
    /// check: a loop that builds such texts ends soon after the deadline.
    pub(crate) fn charge_deferred(&self, steps: usize) {
        let steps = u32::try_from(steps).unwrap_or(u32::MAX);
        let countdown = self.countdown.get().saturating_sub(steps).max(1);
        self.countdown.set(countdown);
    }

    /// [`Runtime::check_time`] on the VM alone.
    #[cold]
    fn check_time(&mut self) -> Result<(), Termination> {
        if let Some(termination) = self.terminating {
            self.countdown.set(1);
            return Err(termination);
        }
        // The work meter: the steps used since the countdown was last set.
        // (A countdown that a host call forced to 1 counts the whole
        // interval: at most one interval too much, and only when it ends a
        // script.)
        let used = TIME_CHECK_INTERVAL.saturating_sub(self.countdown.get());
        self.work.fetch_add(u64::from(used), Ordering::Relaxed);
        self.countdown.set(TIME_CHECK_INTERVAL);
        // Before the request: the host can make one while the gate waits.
        if let Some(gate) = &self.limits.gate {
            gate();
        }
        if self.termination.take() {
            return Err(Termination::HostRequest);
        }
        if let Some(deadline) = self.limits.deadline
            && Instant::now() >= deadline
        {
            return Err(Termination::TimeLimit);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::runtime::{RuntimeConfig, ScriptError};

    /// The gate is called at each time check, at the same steps in every run, after the
    /// work is counted, and not any more after its removal.
    #[test]
    fn the_time_gate_is_called_at_each_time_check() {
        let calls = || {
            let mut rt = Runtime::new(RuntimeConfig::default()).unwrap();
            let meter = Arc::new(AtomicU64::new(0));
            rt.set_work_meter(Arc::clone(&meter));
            let seen: Rc<Cell<Vec<u64>>> = Rc::default();
            let (list, work) = (Rc::clone(&seen), Arc::clone(&meter));
            rt.set_time_gate(Some(Box::new(move || {
                let mut calls = list.take();
                calls.push(work.load(Ordering::Relaxed));
                list.set(calls);
            })));
            rt.eval("for (let i = 0; i < 95000; i++);").unwrap();
            rt.eval("Array.from({length: 50000}, (_, i) => i)").unwrap();
            rt.set_time_gate(None);
            rt.eval("for (let i = 0; i < 95000; i++);").unwrap();
            seen.take()
        };
        let first = calls();
        assert!(first.len() >= 14, "{first:?}");
        assert!(first.windows(2).all(|w| w[0] < w[1]), "{first:?}");
        assert_eq!(first, calls());
    }

    /// The gate can block, and a request of another thread that comes while it blocks ends
    /// the script at once, also inside a `try` block.
    #[test]
    fn a_request_while_the_gate_blocks_ends_the_script() {
        let mut rt = Runtime::new(RuntimeConfig::default()).unwrap();
        let stop = rt.termination_handle();
        let (blocked, is_blocked) = std::sync::mpsc::channel();
        let (go, may_go) = std::sync::mpsc::channel::<()>();
        let calls = Rc::new(Cell::new(0));
        let count = Rc::clone(&calls);
        rt.set_time_gate(Some(Box::new(move || {
            count.set(count.get() + 1);
            if count.get() == 3 {
                blocked.send(()).unwrap();
                let _ = may_go.recv();
            }
        })));
        let other = std::thread::spawn(move || {
            is_blocked.recv().unwrap();
            stop.terminate_always();
            go.send(()).unwrap();
        });
        let result = rt.eval("for (;;) { try { for (;;); } catch {} }");
        other.join().unwrap();
        assert!(
            matches!(
                result,
                Err(ScriptError::Terminated(Termination::HostRequest))
            ),
            "{result:?}"
        );
        assert_eq!(calls.get(), 3);
    }
}
