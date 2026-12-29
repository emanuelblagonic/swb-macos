//! Workers in virtual time (ADR 0057 section 10): the page and its workers run one at a
//! time, in the order of their page time, so that the order does not depend on the threads.
//! The limits of time (5 s for a task, the deadlines of the waits) stay in real time: a
//! machine that is so slow that a script reaches one can still change the result.
//!
//! Each worker has a clock of its own, which starts at the page time of its constructor and
//! moves with the steps of its scripts. [`Turns`] has one flat table of all workers of the
//! page, with the time of the next work of each ([`Seat::next`]). The page's thread is the
//! coordinator. Before it runs a task at the page time T, or jumps to T, it gives *turns* to
//! the workers that have work before T ([`Turns::advance`]): always to the one with the
//! earliest work, then to the one that was made first, and it waits for the end of each turn.
//! A turn ends
//!
//! - when the worker has nothing more to do before the end of its turn ([`Turns::wait`]);
//! - when its clock reaches the end, which is the next work of all others, the page included,
//!   plus [`SLACK_MS`]. In a task the time gate of the interpreter blocks the thread at a
//!   time check ([`Turns::check`]), and the next turn goes on from there;
//! - at its next time check, when it made work for another one: a message, a new worker;
//! - when it waits for an answer of the network ([`Turns::wait_for_answer`]);
//! - when its thread ends, also by a panic ([`Turns::leave`]).
//!
//! **Waits.** A worker's thread waits only here, for its turn, and it has given its turn back
//! then. The page waits only for the end of a turn, so the worker that it waits for runs, and
//! that worker waits for nothing. Each wait of the page has a deadline (`PageWorkers`): then
//! it takes the turn back, which stops the worker at its next time check, and goes on.
//!
//! **The end of a worker** is a part of the order too: `terminate()` makes work for it, and
//! its thread ends in its turn. So what the end does (its ports close, its Blob URLs go, its
//! place goes to the first worker of the queue) happens at the same page time in each run.
//! After the end of the page there are no turns: each thread goes on to its end at once.
//!
//! **The network.** The answers come when the threads of the loader have them. A worker that
//! asked ([`Turns::asks`]) gets its answers, also those of `fetch()` calls that it does not
//! wait for, when the page has nothing more to do at its time, and only when the answers of all
//! requests of all workers are there ([`Turns::release_answers`]): in the order of the table,
//! and those of one worker in the order of its requests. So neither the server nor the network
//! threads decide about the order. Meanwhile the clock does not jump, so no timer comes due.
//! But the tasks that run go on first, for up to [`TASKS_GO_ON_MS`], and the clock of the page
//! goes with them ([`Turns::reached`]): a script that calls `fetch()` runs to its end, and the
//! page gets what it posts. A page that is busy for long does not keep the answers that are
//! there ([`Turns::release_old_answers`]).
//!
//! **Lock.** One lock for the table and all mailboxes, so a message and the time of the work
//! that it makes come in one step. Nothing is called with it.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use swb_net::{Completion, RequestId};
use swb_web::TerminationHandle;

use super::control::Mail;

/// How far a turn goes past the next work of the others, in milliseconds of page time: so
/// two workers that run at the same time do not change places at each time check.
const SLACK_MS: f64 = 1.0;

/// How long a page that always has something to do keeps an answer of the network from a
/// worker, in milliseconds of page time.
const ANSWER_WAITS_MS: f64 = 100.0;

/// How long the tasks of workers go on while an answer of the network is missing, from the
/// first request that has none, in milliseconds of page time. An endless task costs the real
/// time of this for each wait: 14 ms in a fast loop, 3 s in the slowest code that was measured
/// (docs/performance.md).
const TASKS_GO_ON_MS: f64 = 20.0;

/// What gives a worker its next turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    /// Its own time, and mail.
    Mail,
    /// Its own time only: a synchronous call that has its answer, or that sleeps.
    Time,
    /// The answer to this request.
    Answer(RequestId),
}

/// A worker in the table.
struct Seat {
    /// The time of its own next work: a task that stopped in the middle, a timer. Infinite
    /// if it waits for mail, or for a thread.
    own: f64,
    /// The earliest time of the mail that it has not taken.
    mail_due: f64,
    mail: VecDeque<Mail>,
    waits: Waits,
    /// The requests whose answers it has not got, with the page time of each.
    asked: BTreeMap<RequestId, f64>,
    /// The answers that came and that it has not got: ids of `asked`.
    answers: BTreeMap<RequestId, Box<Completion>>,
    /// The answer that it waited for ([`Waits::Answer`]).
    awaited: Option<Box<Completion>>,
    /// Its page time at the end of its last turn, or the start of this one.
    now: f64,
    /// Its last turn ended in the middle of a task.
    in_task: bool,
    /// It has more to do than to wait for a timer or for mail.
    busy: bool,
    /// No script can reach the `Worker` object any more.
    released: bool,
    stop: TerminationHandle,
    /// Its turn starts.
    ready: Arc<Condvar>,
}

impl Seat {
    /// The page time of its next work; infinite without any.
    fn next(&self) -> f64 {
        match self.waits {
            Waits::Mail => self.own.min(self.mail_due),
            Waits::Time => self.own,
            Waits::Answer(_) => f64::INFINITY,
        }
    }

    /// True if an answer has not come yet.
    fn lacks_an_answer(&self) -> bool {
        self.asked.len() > self.answers.len()
    }

    /// The worker gets the answer `id`, if it is there, at the page time `now`.
    fn give_answer(&mut self, id: RequestId, now: f64) {
        self.asked.remove(&id);
        let Some(completion) = self.answers.remove(&id) else {
            return;
        };
        if self.waits == Waits::Answer(id) {
            self.waits = Waits::Time;
            self.awaited = Some(completion);
        } else {
            self.mail.push_back(Mail::Response(completion));
            self.mail_due = self.mail_due.min(now.max(self.now));
            self.busy = true;
        }
    }
}

#[derive(Default)]
struct Table {
    /// By number: the order of the constructors.
    seats: BTreeMap<u64, Seat>,
    /// The worker that has the turn.
    running: Option<u64>,
    /// A worker posted to the page since the start of [`Turns::advance`].
    page_has_work: bool,
    page_ended: bool,
    /// The page time of the worker that ended last.
    last_end: f64,
}

impl Table {
    /// The first worker in the order of the turns with the time of its work, and the time of
    /// the next work of the others.
    fn first(&self) -> Option<(u64, f64, f64)> {
        let mut first: Option<(u64, f64)> = None;
        let mut others = f64::INFINITY;
        for (&number, seat) in &self.seats {
            let next = seat.next();
            match first {
                Some((_, earliest)) if earliest <= next => others = others.min(next),
                _ => {
                    others = first.map_or(f64::INFINITY, |(_, earliest)| earliest);
                    first = Some((number, next));
                }
            }
        }
        first.map(|(number, next)| (number, next, others))
    }
}

/// How [`Turns::advance`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Advance {
    /// No worker has work before the time. True if one had a turn.
    Clear(bool),
    /// A worker posted to the page, which can have earlier work now.
    PageHasWork,
    /// The deadline came first.
    Late,
}

/// See the module comment.
#[derive(Default)]
pub(super) struct Turns {
    table: Mutex<Table>,
    /// A turn ended: the page waits for it.
    turn_ended: Condvar,
    /// The number of seats, for the pages that have none.
    count: AtomicUsize,
    /// The end of the turn that runs (an `f64`): the time check of each turn reads it.
    end: AtomicU64,
}

impl Turns {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_end(&self, end: f64) {
        self.end.store(end.to_bits(), Ordering::Release);
    }

    fn end(&self) -> f64 {
        f64::from_bits(self.end.load(Ordering::Acquire))
    }

    /// True if a worker of the page takes turns. All that a page without workers pays.
    #[inline]
    pub(super) fn any(&self) -> bool {
        self.count.load(Ordering::Relaxed) > 0
    }

    // ----- The life of a seat -----

    /// A worker that was made at the page time `now`. It has no work before
    /// [`Turns::place`]: a worker in the queue waits for a thread.
    pub(super) fn add(&self, number: u64, now: f64, stop: TerminationHandle) {
        let seat = Seat {
            own: f64::INFINITY,
            mail_due: f64::INFINITY,
            mail: VecDeque::new(),
            waits: Waits::Mail,
            asked: BTreeMap::new(),
            answers: BTreeMap::new(),
            awaited: None,
            now,
            in_task: false,
            busy: true,
            released: false,
            stop,
            ready: Arc::default(),
        };
        self.table().seats.insert(number, seat);
        self.count.fetch_add(1, Ordering::Relaxed);
    }

    /// The worker gets its thread: its start is its first work, at the time of its
    /// constructor, or at the end of the worker whose place it gets.
    pub(super) fn place(&self, number: u64, after_an_end: bool) {
        let mut table = self.table();
        let last_end = table.last_end;
        if let Some(seat) = table.seats.get_mut(&number) {
            if after_an_end {
                seat.now = seat.now.max(last_end);
            }
            seat.own = seat.now;
        }
        self.end_turn_of_another(&table, number);
    }

    /// The worker has ended, or never starts. Its turn goes on until [`Turns::leave`].
    /// Returns what it did not take, whose drop can be long.
    pub(super) fn remove(&self, number: u64) -> Option<impl Sized + use<>> {
        let mut table = self.table();
        let seat = table.seats.remove(&number)?;
        table.last_end = seat.now;
        self.count.fetch_sub(1, Ordering::Relaxed);
        Some((seat.mail, seat.answers, seat.awaited))
    }

    /// The thread of the worker is done, and its place is free or taken: the last thing
    /// that it does.
    pub(super) fn leave(&self, number: u64) {
        let mut table = self.table();
        if table.running == Some(number) {
            self.end_turn(&mut table);
        }
    }

    /// The page has ended: every thread goes on without turns.
    pub(super) fn end_page(&self) {
        let mut table = self.table();
        table.page_ended = true;
        table.running = None;
        self.set_end(f64::INFINITY);
        for seat in table.seats.values() {
            seat.ready.notify_all();
        }
    }

    // ----- The thread of a worker -----

    /// Waits for the first turn. Returns the page time of the start.
    pub(super) fn wait_for_start(&self, number: u64) -> f64 {
        let table = self.table();
        self.wait_for_turn(table, number, false)
    }

    /// The time check of the worker, which is at the page time `now`: waits for the next turn
    /// if this one has ended.
    #[inline]
    pub(super) fn check(&self, number: u64, now: f64) {
        if now >= self.end() {
            self.stop_here(number, now);
        }
    }

    #[cold]
    fn stop_here(&self, number: u64, now: f64) {
        let mut table = self.table();
        if let Some(seat) = table.seats.get_mut(&number) {
            seat.now = now;
            seat.own = now;
            seat.in_task = true;
            seat.busy = true;
        }
        self.wait_for_turn(table, number, true);
    }

    /// The worker has nothing to do before the time `own` and what its mail asks for. Waits
    /// for that; also for the stop flag, and for a change of [`Turns::released`] (from
    /// `released`). With `busy` it is not idle: it waits for something that will come. Returns
    /// the page time then.
    pub(super) fn wait(&self, number: u64, now: f64, own: f64, released: bool, busy: bool) -> f64 {
        let mut table = self.table();
        let running = table.running == Some(number);
        let Some(seat) = table.seats.get_mut(&number) else {
            return now;
        };
        let told = seat.stop.is_final() || seat.released != released;
        seat.now = now;
        seat.in_task = false;
        seat.own = if told { now } else { own.max(now) };
        seat.busy = told || busy || !seat.mail.is_empty();
        let next = seat.next();
        if running && next < self.end() {
            // The turn goes on.
            seat.now = next;
            seat.busy = true;
            return next;
        }
        self.wait_for_turn(table, number, false)
    }

    /// A synchronous call waits until the page time `until`, or for the stop flag; the mail
    /// stays.
    pub(super) fn sleep(&self, number: u64, now: f64, until: f64) {
        self.wait_in_call(number, now, until, Waits::Time);
        if let Some(seat) = self.table().seats.get_mut(&number) {
            seat.waits = Waits::Mail;
        }
    }

    /// A synchronous call waits for the answer of the request for which [`Turns::asks`] had
    /// `waits`, or for the stop flag; the mail stays.
    pub(super) fn wait_for_answer(&self, number: u64, now: f64) -> Option<Box<Completion>> {
        let waits = self.table().seats.get(&number).map(|seat| seat.waits)?;
        self.wait_in_call(number, now, now, waits);
        let mut table = self.table();
        let seat = table.seats.get_mut(&number)?;
        seat.waits = Waits::Mail;
        seat.awaited.take()
    }

    fn wait_in_call(&self, number: u64, now: f64, until: f64, waits: Waits) {
        let mut table = self.table();
        if let Some(seat) = table.seats.get_mut(&number) {
            let told = seat.stop.is_final();
            seat.now = now;
            seat.in_task = false;
            seat.own = if told { now } else { until };
            seat.waits = if told { Waits::Time } else { waits };
            seat.busy = until.is_finite();
        }
        self.wait_for_turn(table, number, false);
    }

    /// Gives the turn back, if the worker has it, and waits for the next one. After the end
    /// of the page a running script goes on, and a worker that waits for something waits for
    /// its stop flag. Returns the page time of the start of the turn.
    fn wait_for_turn(&self, mut table: MutexGuard<'_, Table>, number: u64, in_script: bool) -> f64 {
        if table.running == Some(number) {
            self.end_turn(&mut table);
        }
        loop {
            let running = table.running == Some(number);
            let ended = table.page_ended;
            let Some(seat) = table.seats.get_mut(&number) else {
                return 0.0;
            };
            if running || (ended && (in_script || seat.stop.is_final())) {
                return seat.now;
            }
            let ready = Arc::clone(&seat.ready);
            table = ready.wait(table).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn end_turn(&self, table: &mut Table) {
        table.running = None;
        self.set_end(f64::NEG_INFINITY);
        self.turn_ended.notify_all();
    }

    /// The page time `now` of the worker, for what its end starts.
    pub(super) fn note_time(&self, number: u64, now: f64) {
        if let Some(seat) = self.table().seats.get_mut(&number) {
            seat.now = now;
        }
    }

    /// The mail that came, in its order.
    pub(super) fn take(&self, number: u64) -> VecDeque<Mail> {
        let mut table = self.table();
        table
            .seats
            .get_mut(&number)
            .map_or_else(VecDeque::new, |seat| {
                seat.mail_due = f64::INFINITY;
                std::mem::take(&mut seat.mail)
            })
    }

    pub(super) fn released(&self, number: u64) -> bool {
        self.table()
            .seats
            .get(&number)
            .is_none_or(|seat| seat.released)
    }

    // ----- What others tell a worker, on any thread -----

    /// Puts `mail` into the mailbox of the worker, and its work into the table. The mail comes
    /// back if the worker has ended.
    pub(super) fn push(&self, number: u64, mail: Mail) -> Option<Mail> {
        let mut table = self.table();
        let Some(seat) = table.seats.get_mut(&number) else {
            return Some(mail);
        };
        let due = match &mail {
            Mail::Port(mail) => mail.due(),
            Mail::Response(_) | Mail::Bodies => seat.now,
        };
        seat.mail.push_back(mail);
        seat.mail_due = seat.mail_due.min(due.max(seat.now));
        seat.busy = true;
        self.end_turn_of_another(&table, number);
        None
    }

    /// The worker asks the network at its page time `now`. `waits`: it calls
    /// [`Turns::wait_for_answer`] next.
    pub(super) fn asks(&self, number: u64, id: RequestId, now: f64, waits: bool) {
        if let Some(seat) = self.table().seats.get_mut(&number)
            && !seat.stop.is_final()
        {
            seat.asked.insert(id, now);
            if waits {
                seat.waits = Waits::Answer(id);
            }
        }
    }

    /// The worker does not wait for the answer of `id` any more. Returns the answer if it is
    /// there.
    pub(super) fn forgets(&self, number: u64, id: RequestId) -> Option<Box<Completion>> {
        let mut table = self.table();
        let seat = table.seats.get_mut(&number)?;
        seat.asked.remove(&id);
        if seat.waits == Waits::Answer(id) {
            seat.waits = Waits::Mail;
        }
        seat.answers.remove(&id)
    }

    /// The network has an answer for the worker, which gets it with [`Turns::release_answers`].
    /// It comes back if the worker does not wait for it. True if the page must wake up: it can
    /// wait for this answer.
    pub(super) fn answer(
        &self,
        number: u64,
        completion: Box<Completion>,
    ) -> (Option<Box<Completion>>, bool) {
        let mut table = self.table();
        let seat = table.seats.get_mut(&number);
        let Some(seat) = seat.filter(|seat| seat.asked.contains_key(&completion.id)) else {
            return (Some(completion), false);
        };
        seat.answers.insert(completion.id, completion);
        (None, !lacks_an_answer(&table))
    }

    /// The worker was told to end: that is its next work.
    pub(super) fn terminate(&self, number: u64) {
        let mut answers = BTreeMap::new();
        let mut table = self.table();
        if let Some(seat) = table.seats.get_mut(&number) {
            // It waits for nothing more.
            seat.asked.clear();
            std::mem::swap(&mut answers, &mut seat.answers);
            seat.waits = Waits::Time;
            seat.own = seat.now;
            seat.busy = true;
            seat.ready.notify_all();
        }
        self.end_turn_of_another(&table, number);
        // The answers go without the lock.
        drop(table);
    }

    /// No script can reach the `Worker` object any more: the worker looks whether it can end.
    pub(super) fn release(&self, number: u64) {
        let mut table = self.table();
        if let Some(seat) = table.seats.get_mut(&number) {
            seat.released = true;
            // One that has a task or mail looks after it, and one in the queue when it has
            // its thread.
            if !seat.busy {
                seat.own = seat.now;
                seat.busy = true;
            }
        }
    }

    /// The worker that has the turn made work for the page: it waits at its next time check.
    pub(super) fn page_has_work(&self) {
        if self.any() {
            let mut table = self.table();
            table.page_has_work = true;
            self.end_turn_of_another(&table, 0);
        }
    }

    /// The turn of a worker that made work for `number` ends early.
    fn end_turn_of_another(&self, table: &Table, number: u64) {
        if !table.page_ended && table.running.is_some_and(|running| running != number) {
            self.set_end(f64::NEG_INFINITY);
        }
    }

    // ----- The page's thread -----

    /// Gives turns until no worker has work before the page time `until`. With
    /// `stop_for_page` it returns when the page got work. It waits for at most
    /// `deadline`; a worker that still has the turn then stops at its next time check.
    pub(super) fn advance(
        &self,
        until: f64,
        stop_for_page: bool,
        deadline: Option<Instant>,
    ) -> Advance {
        let mut table = self.table();
        table.page_has_work = false;
        let mut any = false;
        loop {
            while table.running.is_some() {
                let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
                table = match left {
                    None => self
                        .turn_ended
                        .wait(table)
                        .unwrap_or_else(PoisonError::into_inner),
                    Some(left) if left.is_zero() => {
                        self.set_end(f64::NEG_INFINITY);
                        return Advance::Late;
                    }
                    Some(left) => {
                        self.turn_ended
                            .wait_timeout(table, left)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0
                    }
                };
            }
            if stop_for_page && table.page_has_work {
                return Advance::PageHasWork;
            }
            let Some((number, next, others)) = table.first().filter(|first| first.1 < until) else {
                return Advance::Clear(any);
            };
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Advance::Late;
            }
            any = true;
            table.running = Some(number);
            self.set_end(others.min(until) + SLACK_MS);
            if let Some(seat) = table.seats.get_mut(&number) {
                seat.now = next;
                seat.ready.notify_all();
            }
        }
    }

    /// The page has nothing more to do at its time `now`: the workers get their answers of the
    /// network, if all are there. Returns true if a worker got one.
    pub(super) fn release_answers(&self, now: f64) -> bool {
        let mut table = self.table();
        !lacks_an_answer(&table) && give_answers(&mut table, now, f64::INFINITY)
    }

    /// While an answer of the network is missing: how far the workers got in what they do, if
    /// that is after the page time `now`. The page goes there and gives turns again, until no
    /// task runs or [`TASKS_GO_ON_MS`] are over. It does not depend on the answers that are
    /// there.
    pub(super) fn reached(&self, now: f64) -> Option<f64> {
        let table = self.table();
        let seats = table.seats.values();
        let asked = seats.clone().flat_map(|seat| seat.asked.values().copied());
        let first_asked = asked.reduce(f64::min)?;
        let reached = seats.clone().map(|seat| seat.now).reduce(f64::max)?;
        let goes_on =
            reached <= first_asked + TASKS_GO_ON_MS || !seats.clone().any(|seat| seat.in_task);
        (reached > now && goes_on).then_some(reached)
    }

    /// The page is at `now` and has more to do: the answers of the network to requests from
    /// before the last [`ANSWER_WAITS_MS`] come now.
    pub(super) fn release_old_answers(&self, now: f64) {
        give_answers(&mut self.table(), now, now - ANSWER_WAITS_MS);
    }

    /// True if a worker has not got an answer of the network.
    pub(super) fn network_pending(&self) -> bool {
        self.table()
            .seats
            .values()
            .any(|seat| !seat.asked.is_empty())
    }

    /// The page time of the next work of all workers.
    pub(super) fn next_time(&self) -> Option<f64> {
        let first = self.table().first();
        first.map(|(_, next, _)| next).filter(|t| t.is_finite())
    }

    /// True if a worker has something to do at the page time `now`, or waits for the network
    /// or for a thread.
    pub(super) fn are_busy(&self, now: f64) -> bool {
        self.table()
            .seats
            .values()
            .any(|seat| seat.busy || !seat.asked.is_empty() || seat.next() <= now)
    }
}

fn lacks_an_answer(table: &Table) -> bool {
    table.seats.values().any(Seat::lacks_an_answer)
}

/// The workers get the answers to the requests from before `asked_before`, at the page time
/// `now`.
fn give_answers(table: &mut Table, now: f64, asked_before: f64) -> bool {
    let mut any = false;
    for seat in table.seats.values_mut() {
        if seat.answers.is_empty() {
            continue;
        }
        let due = |id: &&RequestId| seat.asked.get(*id).is_some_and(|&at| at < asked_before);
        let ids: Vec<RequestId> = seat.answers.keys().filter(due).copied().collect();
        any |= !ids.is_empty();
        for id in ids {
            seat.give_answer(id, now);
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const LONG: Duration = Duration::from_secs(120);

    fn turns(workers: &[(u64, f64)]) -> Turns {
        let turns = Turns::default();
        for &(number, now) in workers {
            turns.add(number, now, TerminationHandle::default());
            turns.place(number, false);
        }
        turns
    }

    /// Gives turns before the time `until`, within a time that is long enough.
    fn advance(turns: &Turns, until: f64, stop_for_page: bool) -> Advance {
        turns.advance(until, stop_for_page, Some(Instant::now() + LONG))
    }

    /// Runs `f` with each number on a thread of its own, after the start of its first turn,
    /// and with the end of a worker's thread after it, also after a panic.
    fn with_threads(
        turns: &Turns,
        numbers: &[u64],
        f: impl Fn(u64, f64) + Sync,
        page: impl FnOnce(),
    ) {
        struct End<'a>(&'a Turns, u64);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.remove(self.1);
                self.0.leave(self.1);
            }
        }
        std::thread::scope(|scope| {
            for &number in numbers {
                let f = &f;
                std::thread::Builder::new()
                    .name("swb-test-worker".to_owned())
                    .spawn_scoped(scope, move || {
                        // The panic of a worker stays in its thread.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let _end = End(turns, number);
                            f(number, turns.wait_for_start(number));
                        }));
                    })
                    .unwrap();
            }
            page();
        });
    }

    /// Each worker counts its own time in steps of 0.5 ms up to 4 ms. The log has the order
    /// of the steps: by time, then by number, with the slack of a turn.
    #[test]
    fn the_earliest_work_goes_first_and_then_the_first_worker() {
        let turns = turns(&[(1, 0.0), (2, 0.0), (3, 2.0)]);
        let log = Mutex::new(Vec::new());
        with_threads(
            &turns,
            &[3, 1, 2],
            |number, start| {
                let mut now = start;
                while now < 4.0 {
                    turns.check(number, now);
                    log.lock().unwrap().push((number, now));
                    now += 0.5;
                }
            },
            || {
                assert_eq!(advance(&turns, 2.0, false), Advance::Clear(true));
                assert!(log.lock().unwrap().iter().all(|step| step.1 < 3.0));
                assert_eq!(advance(&turns, 2.0, false), Advance::Clear(false));
                assert_eq!(advance(&turns, f64::INFINITY, false), Advance::Clear(true));
                assert!(!turns.any());
            },
        );
        let log = log.into_inner().unwrap();
        let expected: Vec<(u64, f64)> = [
            (1, 0.0, 1.0),
            (2, 0.0, 2.0),
            (1, 1.0, 3.0),
            (2, 2.0, 3.0),
            (3, 2.0, 4.0),
            (1, 3.0, 4.0),
            (2, 3.0, 4.0),
        ]
        .into_iter()
        .flat_map(|(number, from, to)| {
            (0..)
                .map(move |i| (number, from + 0.5 * f64::from(i)))
                .take_while(move |step| step.1 < to)
        })
        .collect();
        assert_eq!(log, expected);
    }

    /// A worker that panics in its turn gives it back, and the others and the page go on.
    #[test]
    fn a_panic_gives_the_turn_back() {
        let turns = turns(&[(1, 0.0), (2, 0.0)]);
        let ran = AtomicUsize::new(0);
        with_threads(
            &turns,
            &[1, 2],
            |number, _| {
                ran.fetch_add(1, Ordering::Relaxed);
                assert!(number != 1, "test panic");
            },
            || assert_eq!(advance(&turns, 1.0, false), Advance::Clear(true)),
        );
        assert_eq!(ran.load(Ordering::Relaxed), 2);
        assert!(!turns.any());
    }

    /// Work for the page, or for another worker, ends a turn at the next time check; the page
    /// takes a turn back at its deadline; the end of the page lets all threads go.
    #[test]
    fn a_turn_ends_early() {
        let turns = turns(&[(1, 0.0)]);
        turns.add(2, 0.0, TerminationHandle::default());
        let steps = AtomicUsize::new(0);
        with_threads(
            &turns,
            &[1],
            |number, start| {
                assert!((start - 0.0).abs() < f64::EPSILON);
                turns.check(number, 0.1);
                steps.store(1, Ordering::SeqCst);
                turns.page_has_work();
                turns.check(number, 0.2);
                steps.store(2, Ordering::SeqCst);
                // An endless loop without page time.
                while turns.end().is_finite() {
                    std::thread::yield_now();
                }
                turns.check(number, 0.3);
                steps.store(3, Ordering::SeqCst);
            },
            || {
                assert_eq!(advance(&turns, 9.0, true), Advance::PageHasWork);
                assert_eq!(steps.load(Ordering::SeqCst), 1);
                let soon = Some(Instant::now() + Duration::from_millis(5));
                assert_eq!(turns.advance(9.0, true, soon), Advance::Late);
                assert!(steps.load(Ordering::SeqCst) < 3);
                // The worker waits at its check when the page ends.
                while turns.table().running.is_some() {
                    std::thread::yield_now();
                }
                turns.end_page();
            },
        );
        assert_eq!(steps.load(Ordering::SeqCst), 3);
        turns.remove(2);
    }

    fn answer_of(id: RequestId) -> Box<Completion> {
        Box::new(Completion {
            id,
            client: 0,
            result: Err(swb_net::NetError::Aborted),
            kind: swb_net::ResponseKind::Basic,
            reservation: None,
            late: None,
            timing: None,
            followed: false,
            prepared: None,
        })
    }

    /// The network has the answer `id` for the worker. True if the page must wake up.
    fn arrives(turns: &Turns, number: u64, id: RequestId) -> bool {
        let (refused, wake) = turns.answer(number, answer_of(id));
        assert!(refused.is_none());
        wake
    }

    /// The answers of the network come when all are there, and a page that is busy for long
    /// does not keep them. A worker that waits for one gets it and not its other mail.
    #[test]
    fn answers_come_together_in_the_order_of_the_table() {
        let turns = turns(&[(1, 0.0), (2, 0.0)]);
        let order = Mutex::new(Vec::new());
        with_threads(
            &turns,
            &[1, 2],
            |number, now| {
                for round in 0..2 {
                    let id = 10 * round + number;
                    turns.asks(number, id, now, true);
                    let answer = turns.wait_for_answer(number, now).unwrap();
                    assert_eq!(answer.id, id);
                    assert!(turns.take(number).is_empty());
                    order.lock().unwrap().push(id);
                }
            },
            || {
                assert_eq!(advance(&turns, 1.0, false), Advance::Clear(true));
                assert!(turns.network_pending() && turns.next_time().is_none());
                assert!(!arrives(&turns, 2, 2));
                assert!(!turns.release_answers(0.0), "the first one waits");
                assert!(arrives(&turns, 1, 1));
                assert!(turns.release_answers(0.0));
                assert_eq!(advance(&turns, 1.0, false), Advance::Clear(true));
                assert_eq!(*order.lock().unwrap(), [1, 2]);
                // A busy page: only the old answers, without the others.
                arrives(&turns, 2, 12);
                turns.release_old_answers(ANSWER_WAITS_MS);
                assert_eq!(turns.next_time(), None);
                turns.release_old_answers(ANSWER_WAITS_MS + 1.0);
                assert_eq!(turns.next_time(), Some(0.0));
                assert_eq!(advance(&turns, 1.0, false), Advance::Clear(true));
                assert!(turns.network_pending() && !turns.release_answers(0.0));
                arrives(&turns, 1, 11);
                assert!(turns.release_answers(0.0));
                assert_eq!(advance(&turns, 1.0, false), Advance::Clear(true));
            },
        );
        assert_eq!(*order.lock().unwrap(), [1, 2, 12, 11]);
    }

    /// The answers to calls that the worker does not wait for are mail in the order of the
    /// calls; one that the worker waits for comes before; one that it forgot does not come.
    #[test]
    fn the_answers_of_one_worker_come_in_the_order_of_its_requests() {
        let turns = turns(&[(1, 5.0)]);
        let mail = Mutex::new(Vec::new());
        with_threads(
            &turns,
            &[1],
            |number, now| {
                for id in [1, 2, 3, 4] {
                    turns.asks(number, id, now, id == 4);
                }
                assert!(turns.forgets(number, 2).is_none());
                assert_eq!(turns.wait_for_answer(number, now).unwrap().id, 4);
                // The others are there, and have not ended the wait.
                let end = turns.wait(number, now, f64::INFINITY, false, true);
                mail.lock().unwrap().push(end);
                for mail_of in turns.take(number) {
                    if let Mail::Response(completion) = mail_of {
                        mail.lock().unwrap().push(completion.id as f64);
                    }
                }
            },
            || {
                assert_eq!(advance(&turns, 6.0, false), Advance::Clear(true));
                let (refused, wake) = turns.answer(1, answer_of(2));
                assert!(refused.is_some() && !wake);
                assert!(!arrives(&turns, 1, 4) && !arrives(&turns, 1, 3));
                assert!(!turns.release_answers(7.0));
                assert!(arrives(&turns, 1, 1));
                assert!(turns.release_answers(7.0));
                assert!(!turns.network_pending() && turns.are_busy(0.0));
                assert_eq!(advance(&turns, 8.0, false), Advance::Clear(true));
            },
        );
        assert_eq!(*mail.lock().unwrap(), [7.0, 1.0, 3.0]);
    }
}
