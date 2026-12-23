//! Tests of the hub with several threads (ADR 0057 section 5), and of two runtimes on two
//! threads that send each other messages through it (section 6).
//!
//! In the first part a [`Side`] does on the plain data of the hub what a runtime does: so
//! a test makes thousands of steps in a short time. The registry checks itself
//! ([`Registry::check`]) while other threads are between any two steps.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::hub::{Content, Message, MessageBudget, PortHub, Registry};
use super::{OwnedRecord, PortMail, PortMailbox, RuntimeTag};
use crate::page_budget::ByteCount;
use crate::structured::Serialized;
use crate::{
    BlobUrlStore, ClockMode, ClockSeed, PageClock, PageShared, ScriptRuntime, TerminationHandle,
    WorkerPort, WorkerShared, WorkerStart, WorkerSurroundings,
};

/// The types that go to another thread, or that several threads use, can do so. The
/// compiler checks it.
#[test]
fn the_types_that_threads_share_can_be_shared() {
    fn shared<T: Send + Sync>() {}
    shared::<PageShared>();
    shared::<WorkerShared>();
    shared::<PortHub>();
    shared::<PortMail>();
    shared::<PortMailbox>();
    shared::<MessageBudget>();
    shared::<super::Charge>();
    shared::<OwnedRecord>();
    shared::<Serialized>();
    shared::<crate::runtime::ConsoleBuffer>();
    shared::<crate::page_budget::PageBudgets>();
    shared::<BlobUrlStore>();
    shared::<crate::file_api::BlobBytes>();
    shared::<ClockSeed>();
    shared::<WorkerStart>();
    shared::<WorkerPort>();
    shared::<super::WorkerReport>();
}

impl Registry {
    /// Each port has one place: a home, a queue or the flight; and partners name each
    /// other.
    fn check(&self) {
        let mut places: HashMap<u64, usize> = self.entries.keys().map(|&id| (id, 0)).collect();
        let homes = self.entries.iter().filter(|(_, e)| e.home.is_some());
        let queued = self
            .entries
            .values()
            .flat_map(|e| e.queue.iter().flat_map(Message::ports));
        for id in homes
            .map(|(id, _)| id)
            .chain(queued)
            .chain(self.travellers())
        {
            // The id of a closed port can be in a record that waits.
            if let Some(count) = places.get_mut(id) {
                *count += 1;
            }
        }
        assert!(places.values().all(|&n| n == 1), "{places:?}");
        for (id, entry) in &self.entries {
            if let Some(partner) = entry.partner {
                assert_eq!(self.entries[&partner].partner, Some(*id));
            }
        }
    }
}

/// A runtime without its scripts: a tag, a budget and a mailbox.
struct Side {
    hub: Arc<PortHub>,
    tag: RuntimeTag,
    budget: Arc<MessageBudget>,
    mails: Receiver<PortMail>,
}

impl Side {
    fn new(hub: &Arc<PortHub>, bytes: &ByteCount) -> Side {
        let tag = hub.new_tag();
        let (sender, mails) = mpsc::channel();
        hub.register_mailbox(
            tag,
            PortMailbox::new(move |mail| {
                let _ = sender.send(mail);
            }),
        );
        Side {
            hub: Arc::clone(hub),
            tag,
            budget: Arc::new(MessageBudget::in_page(bytes)),
            mails,
        }
    }

    /// A new channel of this side: the ids of its ports.
    fn channel(&self) -> (u64, u64) {
        let places = self.budget.admit_ports().unwrap();
        let mut registry = self.hub.registry();
        let (first, second) = (registry.fresh_id(), registry.fresh_id());
        registry.insert_pair(first, second, self.tag, places);
        (first, second)
    }

    /// The port `id`, which another side detached, gets its object here and starts.
    fn adopt_and_start(&self, id: u64) -> bool {
        let open = self.hub.registry().adopt(id, self.tag);
        self.start(id);
        open
    }

    /// `port.start()`: the mail, if the port wants one, goes to this side like any other.
    fn start(&self, id: u64) {
        let pump = {
            let mut registry = self.hub.registry();
            if let Some(entry) = registry.entries.get_mut(&id) {
                entry.enabled = true;
            }
            registry.want_pump(id)
        };
        send(pump);
    }

    /// `postMessage(number, ports)` of the port `from`; `ports` are of this side.
    fn post(&self, from: u64, number: u32, ports: &[u64]) {
        let record = Serialized::number(number).with_ports(ports.to_vec());
        let charge = self.budget.admit(record.message_bytes(), "message");
        for &id in ports {
            self.hub.registry().detach(id);
        }
        let pump = {
            let mut registry = self.hub.registry();
            let target = registry.route(from, Message::new(record, charge.unwrap()));
            target.and_then(|id| registry.want_pump(id))
        };
        send(pump);
    }

    /// The task of the port `id`: its next message, if it still lives here.
    fn deliver(&self, id: u64) -> Option<OwnedRecord> {
        let message = self.hub.registry().take_message(id, self.tag)?;
        let Message {
            content,
            mut charge,
        } = message;
        charge.settle();
        let Content::Record(record) = content else {
            panic!("{content:?}");
        };
        Some(OwnedRecord::new(&self.hub, record))
    }

    /// The end of that task.
    fn end_task(&self, id: u64) {
        let pump = {
            let mut registry = self.hub.registry();
            registry.end_pump(id, self.tag);
            registry.want_pump(id)
        };
        send(pump);
    }

    fn mail(&self) -> PortMail {
        let mail = self.mails.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(mail.home, self.tag);
        mail
    }

    fn close(&self, id: u64) {
        self.hub.reap();
        self.hub.registry().remove(id);
    }
}

fn send(pump: Option<super::Pump>) {
    if let Some(pump) = pump {
        pump.mailbox.unwrap().deliver(PortMail {
            home: pump.home,
            id: pump.id,
            due: 0.0,
        });
    }
}

/// Eight threads post into ports of one home: each message arrives once, and those of one
/// sender in their order.
#[test]
fn posts_of_many_threads_arrive_in_the_order_of_each_sender() {
    const SENDERS: usize = 8;
    const MESSAGES: u32 = 2000;
    let hub: Arc<PortHub> = Arc::default();
    let bytes = ByteCount::default();
    let home = Side::new(&hub, &bytes);
    let start = Barrier::new(SENDERS);
    let mut next: HashMap<u64, u32> = HashMap::new();
    thread::scope(|scope| {
        for _ in 0..SENDERS {
            let side = Side::new(&hub, &bytes);
            let (from, to) = side.channel();
            hub.registry().detach(to);
            assert!(home.adopt_and_start(to));
            next.insert(to, 0);
            let start = &start;
            scope.spawn(move || {
                start.wait();
                for number in 0..MESSAGES {
                    side.post(from, number, &[]);
                }
            });
        }
        for _ in 0..SENDERS as u32 * MESSAGES {
            let id = home.mail().id;
            let record = home.deliver(id).unwrap();
            let expected = next.get_mut(&id).unwrap();
            assert_eq!(record.as_number(), Some(*expected));
            *expected += 1;
            home.end_task(id);
        }
    });
    assert!(home.mails.try_recv().is_err(), "one task for each message");
    assert!(next.values().all(|&n| n == MESSAGES));
    assert_eq!(bytes.load(Ordering::Relaxed), 0);
    for &id in next.keys() {
        home.close(id);
    }
    // The other ends have a home that never closed them.
    assert_eq!(hub.live(), SENDERS);
}

/// Ends the other threads of a test when its thread panics, so that the test fails and does
/// not wait for ever.
struct EndOnPanic<'a>(&'a AtomicBool);

impl Drop for EndOnPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Release);
        }
    }
}

/// A port goes back and forth between two threads, in messages, while a third one posts
/// into it and a fourth one sweeps and checks the registry again and again. Nothing is
/// lost: a sweep never takes a port on its way. Each message is delivered once, in order,
/// wherever the port is.
#[test]
fn a_port_travels_while_others_post_to_it_and_sweep() {
    const MESSAGES: u32 = 4000;
    let hub: Arc<PortHub> = Arc::default();
    let bytes = ByteCount::default();
    let seen = AtomicU64::new(0);
    let done = AtomicBool::new(false);
    let trips = AtomicU64::new(0);
    let sender = Side::new(&hub, &bytes);
    let (source, traveller) = sender.channel();
    let sides = [Side::new(&hub, &bytes), Side::new(&hub, &bytes)];
    // The road between the two sides: each has one end.
    let (here, there) = sides[0].channel();
    hub.registry().detach(there);
    assert!(sides[1].adopt_and_start(there));
    sides[0].start(here);
    hub.registry().detach(traveller);
    assert!(sides[0].adopt_and_start(traveller));
    thread::scope(|scope| {
        let (hub, seen, done, trips) = (&hub, &seen, &done, &trips);
        scope.spawn(move || {
            for number in 0..MESSAGES {
                sender.post(source, number, &[]);
            }
            sender
        });
        for (side, road) in sides.into_iter().zip([here, there]) {
            scope.spawn(move || {
                let _end = EndOnPanic(done);
                loop {
                    let Ok(mail) = side.mails.recv_timeout(Duration::from_millis(1)) else {
                        if done.load(Ordering::Acquire) {
                            break;
                        }
                        continue;
                    };
                    let Some(mut record) = side.deliver(mail.id) else {
                        // The mail of a port that left: nothing.
                        assert_eq!(mail.id, traveller);
                        side.end_task(mail.id);
                        continue;
                    };
                    if mail.id == road {
                        assert_eq!(record.ports(), [traveller]);
                        assert!(side.adopt_and_start(traveller), "the port was lost");
                        record.forget_ports();
                        trips.fetch_add(1, Ordering::Relaxed);
                    } else {
                        let number = u64::from(record.as_number().unwrap());
                        assert_eq!(seen.fetch_add(1, Ordering::AcqRel), number);
                        // The listener sends its own port away; what waits moves with it.
                        side.post(road, 0, &[traveller]);
                        if number == u64::from(MESSAGES) - 1 {
                            done.store(true, Ordering::Release);
                        }
                    }
                    side.end_task(mail.id);
                }
            });
        }
        scope.spawn(move || {
            let _end = EndOnPanic(done);
            while !done.load(Ordering::Acquire) {
                let mut registry = hub.registry();
                registry.check();
                registry.sweep();
                assert_eq!(registry.entries.len(), 4);
                registry.check();
                drop(registry);
                // The lock is not fair: a loop without a pause would keep it.
                thread::sleep(Duration::from_micros(5));
            }
        });
    });
    assert_eq!(seen.load(Ordering::Relaxed), u64::from(MESSAGES));
    assert!(trips.load(Ordering::Relaxed) >= u64::from(MESSAGES) - 1);
    for id in [source, here, there, traveller] {
        hub.registry().remove(id);
    }
    assert_eq!(hub.live(), 0);
    assert_eq!(bytes.load(Ordering::Relaxed), 0);
}

/// The two ends of a pair go at the same time, one by `close()` and one because its object
/// is freed, while the second one's side still posts a port into it. Whatever comes first,
/// nothing is left: no entry, no message, no place in a budget.
#[test]
fn both_ends_close_at_the_same_time() {
    const ROUNDS: usize = 3000;
    let hub: Arc<PortHub> = Arc::default();
    let bytes = ByteCount::default();
    let (one, two) = (Side::new(&hub, &bytes), Side::new(&hub, &bytes));
    let budgets = [Arc::clone(&one.budget), Arc::clone(&two.budget)];
    let turn = Barrier::new(2);
    let (give, pairs) = mpsc::channel();
    thread::scope(|scope| {
        let turn = &turn;
        scope.spawn(move || {
            for _ in 0..ROUNDS {
                let (mine, other) = one.channel();
                one.start(mine);
                one.hub.registry().detach(other);
                give.send(other).unwrap();
                turn.wait();
                // Deliver what came so far, then close.
                if let Ok(mail) = one.mails.try_recv() {
                    drop(one.deliver(mail.id));
                    one.end_task(mail.id);
                }
                one.close(mine);
                turn.wait();
            }
        });
        scope.spawn(move || {
            for number in 0..ROUNDS as u32 {
                let mine = pairs.recv().unwrap();
                assert!(two.adopt_and_start(mine));
                let (kept, sent) = two.channel();
                turn.wait();
                two.post(mine, number, &[sent]);
                two.hub.doom(&[mine, kept]);
                two.hub.reap();
                turn.wait();
                two.hub.registry().check();
            }
        });
    });
    assert_eq!(hub.live(), 0);
    for budget in budgets {
        assert_eq!((budget.waiting(), budget.ports()), (0, 0));
    }
    assert_eq!(bytes.load(Ordering::Relaxed), 0);
}

/// 64 threads fill one message budget to its last place: no more than its limit get in,
/// and all places come back.
#[test]
fn many_threads_fill_the_budget_of_messages() {
    const THREADS: usize = 64;
    let bytes = ByteCount::default();
    let budget = Arc::new(MessageBudget::in_page(&bytes));
    let start = Barrier::new(THREADS);
    let full = Barrier::new(THREADS);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                let charges: Vec<_> = std::iter::from_fn(|| budget.admit(16, "message")).collect();
                let ports: Vec<_> = std::iter::from_fn(|| budget.admit_ports::<2>()).collect();
                full.wait();
                assert_eq!(budget.waiting(), super::MAX_WAITING);
                assert_eq!(budget.waiting_bytes(), 16 * super::MAX_WAITING as u64);
                assert_eq!(budget.ports(), super::MAX_PORTS);
                full.wait();
                drop((charges, ports));
            });
        }
    });
    assert_eq!((budget.waiting(), budget.ports()), (0, 0));
    assert_eq!(bytes.load(Ordering::Relaxed), 0);
    assert!(budget.admit(1, "message").is_some());
}

// ----- Runtimes -----

/// A runtime of a page with a clock in `mode`.
fn page(mode: ClockMode) -> ScriptRuntime {
    ScriptRuntime::new(PageClock::new(mode, Some(0.0))).unwrap()
}

/// What a worker of `page` gets, and the mails for it.
fn worker_parts(page: &ScriptRuntime) -> (ClockSeed, WorkerShared, Receiver<PortMail>) {
    let (sender, mails) = mpsc::channel();
    let surroundings = WorkerSurroundings {
        page: page.shared().page().clone(),
        blob_urls: page.blob_urls(),
        frame: 0,
        url: Arc::from("http://a.test/w.js"),
        secure: true,
        broadcast_key: crate::broadcast_channel::own_key(),
    };
    let shared = WorkerShared {
        surroundings,
        stop: TerminationHandle::default(),
        mailbox: PortMailbox::new(move |mail| {
            let _ = sender.send(mail);
        }),
    };
    (page.clock().seed(), shared, mails)
}

fn worker(seed: ClockSeed, shared: WorkerShared) -> ScriptRuntime {
    let clock = PageClock::from_seed(seed);
    ScriptRuntime::for_worker_of_page(clock, "w", shared).unwrap()
}

fn run(runtime: &mut ScriptRuntime, source: &str) {
    runtime.run_classic_script(source, "test").unwrap();
}

/// The JSON text of `source`.
fn value(runtime: &mut ScriptRuntime, source: &str) -> String {
    match runtime.evaluate(source, crate::JsonForm::Strict) {
        crate::Evaluation::Value(value) => value,
        crate::Evaluation::Error(error) => panic!("{source}: {error}"),
    }
}

/// The global `name`, a port, leaves `runtime` in a record.
fn transfer(runtime: &mut ScriptRuntime, name: &str) -> OwnedRecord {
    let hub = Arc::clone(crate::state::state(&runtime.rt).unwrap().ports.hub());
    runtime
        .task("a transfer", |rt| {
            let swb_js::Value::Object(port) = rt.eval_named(name, "test")? else {
                panic!("{name} is no object");
            };
            let null = swb_js::Value::Null;
            let transfer = [port];
            let record =
                crate::structured::serialize_for_transfer(rt, null, &transfer, None).unwrap();
            crate::structured::detach_transfer(rt, &transfer).unwrap();
            Ok(OwnedRecord::new(&hub, record))
        })
        .unwrap()
}

/// The port of `record` becomes the global `port` of `runtime`.
fn receive(runtime: &mut ScriptRuntime, mut record: OwnedRecord) {
    runtime
        .task("a receiver", |rt| {
            let (_, ports) = crate::structured::deserialize_with_ports(rt, 0, &record).unwrap();
            record.forget_ports();
            let global = rt.global(0).unwrap();
            let key = rt.key_from_str("port").unwrap();
            rt.create_data_property(global, key, ports[0].into())
                .unwrap();
            Ok(())
        })
        .unwrap();
}

/// The page hands the port mails of other threads to its runtime.
fn hand_over(page: &mut ScriptRuntime) {
    for mail in page.shared().take_port_mail() {
        page.receive_port_mail(mail);
    }
}

const FOR_EVER: Duration = Duration::from_secs(3600);

/// A page and a worker on its own thread play 2,000 messages back and forth through a
/// port that came from the page, with a port in some of them. The page's loop sleeps until
/// its wake function is called.
#[test]
fn a_page_and_a_worker_thread_talk_through_a_port() {
    let mut page = page(ClockMode::Real);
    let (wake, woken) = mpsc::channel();
    page.shared().set_page_waker(Arc::new(move || {
        let _ = wake.send(());
    }));
    run(
        &mut page,
        "const c = new MessageChannel(); let last = 0; let kept = []; let closed = false;
         c.port1.onmessage = (e) => {
             if (e.data !== last + 1) throw new Error('order: ' + e.data);
             kept.push(...e.ports);
             last = e.data + 1;
             if (last < 2000) c.port1.postMessage(last); else { c.port1.close(); closed = true; }
         };
         var port2 = c.port2;",
    );
    let record = transfer(&mut page, "port2");
    let (seed, shared, mails) = worker_parts(&page);
    let hub = page.shared().page().clone();
    let thread = thread::spawn(move || {
        let mut worker = worker(seed, shared);
        receive(&mut worker, record);
        run(
            &mut worker,
            "const keep = [];
             let last = false;
             port.onmessage = (e) => {
                 last = e.data === 1998;
                 const extra = [];
                 if (e.data % 100 === 0) {
                     const c = new MessageChannel();
                     keep.push(c.port1);
                     extra.push(c.port2);
                 }
                 port.postMessage(e.data + 1, extra);
             };
             console.log('worker ready');",
        );
        // The loop of a worker: the tasks, then the next mail. The start of the port
        // queued a task if the first message was there already.
        worker.run_due_tasks(FOR_EVER);
        while let Ok(mail) = mails.recv_timeout(Duration::from_secs(20)) {
            worker.receive_port_mail(mail);
            worker.run_due_tasks(FOR_EVER);
            if value(&mut worker, "last") == "true" {
                break;
            }
        }
        worker.waiting_messages()
    });
    run(&mut page, "c.port1.postMessage(0)");
    while value(&mut page, "closed") == "false" {
        woken.recv_timeout(Duration::from_secs(20)).unwrap();
        hand_over(&mut page);
        page.run_due_tasks(FOR_EVER);
    }
    thread.join().unwrap();
    assert_eq!(value(&mut page, "[last, kept.length]"), "[2000,20]");
    assert_eq!(page.waiting_messages(), 0);
    // The worker's thread is gone, with its ports: the page's 20 have no partner.
    assert_eq!(hub.live_message_ports(), 20);
    assert_eq!(page.console_messages()[0].text, "worker ready");
}

/// A mail for a port that has moved does nothing, and the runtime where the port is now
/// gets the message from its own mail.
#[test]
fn a_mail_for_a_port_that_moved_does_nothing() {
    let mut page = page(ClockMode::Real);
    let (seed, shared, first_mails) = worker_parts(&page);
    let mut first = worker(seed, shared);
    let (seed, shared, second_mails) = worker_parts(&page);
    let mut second = worker(seed, shared);
    run(
        &mut page,
        "const c = new MessageChannel(); var port2 = c.port2;",
    );
    let record = transfer(&mut page, "port2");
    receive(&mut first, record);
    run(
        &mut first,
        "port.onmessage = () => { throw new Error('moved') };",
    );
    run(&mut page, "c.port1.postMessage('hello')");
    // The mail is on its way when the port goes on.
    let record = transfer(&mut first, "port");
    let late = first_mails.try_recv().unwrap();
    first.receive_port_mail(late);
    assert_eq!(first.run_due_tasks(FOR_EVER), 0);
    receive(&mut second, record);
    run(
        &mut second,
        "var got = []; port.onmessage = (e) => got.push(e.data);",
    );
    // The runtime that starts a port queues its task itself.
    assert!(second_mails.try_recv().is_err());
    second.run_due_tasks(FOR_EVER);
    assert_eq!(value(&mut second, "got"), "[\"hello\"]");
    // A mail for another runtime does nothing either.
    second.receive_port_mail(late);
    assert_eq!(second.run_due_tasks(FOR_EVER), 0);
    // To the page and back: the page takes the mail with a number of its own.
    run(
        &mut page,
        "c.port1.onmessage = (e) => { log.push(e.data) }; var log = [];",
    );
    run(&mut second, "port.postMessage(1); port.postMessage(2);");
    assert!(page.shared().has_mail());
    assert_eq!(page.next_task_time(), None);
    hand_over(&mut page);
    assert!(!page.shared().has_mail());
    run(&mut page, "setTimeout(() => log.push('timer'), 0)");
    page.run_due_tasks(FOR_EVER);
    assert_eq!(value(&mut page, "log"), "[1,\"timer\",2]");
}

/// No lock is held at a time check, where the thread of a worker can wait for its turn while
/// the page goes on (ADR 0057 sections 5 and 10). The gate tries each lock of the hub and of
/// the store of Blob URLs, in scripts whose time is spent in the natives that use them.
#[test]
fn no_lock_is_held_at_a_time_check() {
    let mut page = page(ClockMode::Virtual);
    let (seed, shared, _mails) = worker_parts(&page);
    let mut worker = worker(seed, shared);
    run(
        &mut page,
        "const c = new MessageChannel(); var port2 = c.port2;",
    );
    let record = transfer(&mut page, "port2");
    receive(&mut worker, record);
    let hub = Arc::clone(crate::state::state(&worker.rt).unwrap().ports.hub());
    let urls = worker.blob_urls();
    let console = Arc::clone(&crate::state::state(&worker.rt).unwrap().console);
    let checks = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&checks);
    worker.set_time_gate(Box::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        assert!(hub.is_unlocked(), "a lock of the hub is held");
        assert!(urls.is_unlocked(), "the lock of the Blob URLs is held");
        assert!(console.is_unlocked(), "the console is locked");
    }));
    for script in [
        "for (let i = 0; i < 20000; i++) port.postMessage({i, a: [1, 2, 3]});",
        "for (let i = 0; i < 300; i++) port.postMessage('x'.repeat(100000) + i);",
        "for (let i = 0; i < 300; i++) { const b = new ArrayBuffer(1e6); port.postMessage(b, [b]); }",
        "for (let i = 0; i < 5000; i++) { const c = new MessageChannel(); port.postMessage(0, [c.port1]); c.port2.postMessage(i); }",
        "for (let i = 0; i < 3000; i++) { const c = new MessageChannel(); c.port1.onmessage = () => {}; \
           for (let k = 0; k < 10; k++) c.port2.postMessage(k); c.port1.close(); }",
        "for (let i = 0; i < 3000; i++) URL.revokeObjectURL(URL.createObjectURL(new Blob(['x'.repeat(20000)])));",
        "for (let i = 0; i < 1000; i++) console.log({i, list: new Array(100).fill('text')});",
        "for (let i = 0; i < 3000; i++) structuredClone({m: new Map([[i, [i]]]), b: new Uint8Array(50000)});",
        "for (let i = 0; i < 3000; i++) setTimeout(() => {}, i);",
    ] {
        let before = checks.load(Ordering::Relaxed);
        run(&mut worker, script);
        worker.run_due_tasks(FOR_EVER);
        let these = checks.load(Ordering::Relaxed) - before;
        println!("{these} checks: {script}");
    }
    assert!(checks.load(Ordering::Relaxed) > 100);
}

/// A port whose partner closed "in an earlier task": before the task of the runtime that
/// asks started, on whatever thread it closed.
#[test]
fn a_partner_that_closed_on_another_thread_closed_in_an_earlier_task() {
    let mut page = page(ClockMode::Virtual);
    let (seed, shared, _mails) = worker_parts(&page);
    let mut worker = worker(seed, shared);
    run(
        &mut page,
        "const c = new MessageChannel(); var port2 = c.port2; c.port1.start();
         var post = () => { const b = new ArrayBuffer(1); c.port1.postMessage(0, [b]); return b.byteLength };",
    );
    let record = transfer(&mut page, "port2");
    receive(&mut worker, record);
    // Open: the buffer detaches.
    assert_eq!(value(&mut page, "post()"), "0");
    // The worker closes it while a task of the page runs.
    page.task("a task", |rt| {
        run(&mut worker, "port.close()");
        let length = rt.eval_named("post()", "test")?;
        assert_eq!(length, swb_js::Value::number(0.0), "not in an earlier task");
        Ok(())
    })
    .unwrap();
    assert_eq!(value(&mut page, "post()"), "1");
}

/// The Blob URLs of a page and of its workers are in one store; a runtime of another
/// origin has another one.
#[test]
fn a_worker_shares_the_blob_urls_of_its_agent() {
    let mut page = page(ClockMode::Virtual);
    let (seed, shared, _mails) = worker_parts(&page);
    let url = value(&mut page, "URL.createObjectURL(new Blob(['page']))");
    let theirs = thread::spawn(move || {
        let mut worker = worker(seed, shared);
        let url = url.trim_matches('"');
        assert_eq!(worker.blob_urls().get(url).unwrap().0.to_vec(), b"page");
        run(&mut worker, &format!("URL.revokeObjectURL('{url}')"));
        let first = value(&mut worker, "URL.createObjectURL(new Blob(['worker']))");
        let first = first.trim_matches('"').to_owned();
        let store = worker.blob_urls();
        assert!(store.get(&first).is_some());
        worker.remove_blob_urls_of(crate::DocumentKey::FIRST);
        assert!(store.get(&first).is_none());
        value(&mut worker, "URL.createObjectURL(new Blob(['worker']))")
    })
    .join()
    .unwrap();
    let store = page.blob_urls();
    assert_eq!(
        store.get(theirs.trim_matches('"')).unwrap().0.to_vec(),
        b"worker"
    );
    let frame = ScriptRuntime::for_frame(page.clock().clone(), 1, &page.shared(), true).unwrap();
    assert!(frame.blob_urls().get(theirs.trim_matches('"')).is_none());
}
