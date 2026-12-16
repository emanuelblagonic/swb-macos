//! The global object of a dedicated worker: `WorkerGlobalScope`,
//! `DedicatedWorkerGlobalScope`, `WorkerLocation` and `WorkerNavigator`
//! (HTML §10.2.1 and §10.3,
//! <https://html.spec.whatwg.org/multipage/workers.html#the-workerglobalscope-common-interface>;
//! ADR 0057 section 3).
//!
//! A worker's runtime uses the binding state of a page: one
//! [`crate::state::DocState`], whose host has an empty document and the URL
//! of the script. "The window" in the other modules (the listeners, the
//! handlers, the timers, the error reports) is the global object. So this
//! module has only what a worker has besides: the members of the four
//! interfaces, most of which call the functions of `Window`, and the
//! [`WorkerScope`]: the end of the runtime that its owner sees
//! ([`WorkerOwner`]).
//!
//! The global object is its own `this` value; there is no `WindowProxy`.
//! The members of `DedicatedWorkerGlobalScope` are own properties of the
//! global object and those of `WorkerGlobalScope` are on its prototype (Web
//! IDL `[Global]`; measured in Chromium 148, `tools/probes/worker-global.json`,
//! as everything below).
//!
//! - After `close()` the running task goes on with its microtasks and may
//!   still post messages; no other task runs, also none that was in the
//!   queue.
//! - An exception that no `error` listener cancels goes to the owner. The
//!   exception of an `error` listener itself follows the error that it
//!   handled.
//! - `importScripts()` parses all its URLs before it loads the first one.
//!   It cannot load yet (step 3.5 of M22), so the first script fails with
//!   the `NetworkError` of a script that is not there.

use swb_js::{Gc, Object, Runtime, SourceLocation, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform, RealmTraits};
use crate::clock::DocumentClock;
use crate::generated as g;
use crate::generated::location::LocationImpl;
use crate::generated::navigator::NavigatorImpl;
use crate::generated::types::{
    DomStringOrFunction, RequestInit, StructuredSerializeOptions, VoidFunction,
};
use crate::generated::window::WindowImpl;
use crate::state::{NOT_A_NODE, WebState, engine_mut, no_data, state, state_mut, window_object};
use crate::structured::Serialized;

/// An exception that a worker did not handle (HTML "report an exception":
/// what the owner's `ErrorEvent` at the `Worker` gets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerError {
    /// The message, with Chromium's `Uncaught ` in front.
    pub message: String,
    /// The URL of the script; empty if it is not known.
    pub filename: String,
    /// The line from 1 (0 if it is not known).
    pub line: u32,
    /// The column from 1 (0 if it is not known).
    pub column: u32,
}

impl WorkerError {
    /// The error with the message `message` at `location`.
    pub(crate) fn new(message: &str, location: Option<&SourceLocation>) -> WorkerError {
        WorkerError {
            message: message.to_owned(),
            filename: location.map(|l| l.name.clone()).unwrap_or_default(),
            line: location.map_or(0, |l| l.line),
            column: location.map_or(0, |l| l.column),
        }
    }
}

/// What a worker's runtime gives to its owner, in the order in which it
/// happens. The calls come in the middle of a task, so they must not enter
/// the runtime.
pub trait WorkerOwner {
    /// `postMessage()` of the worker: the record of the message. Its
    /// transfer list is already detached in the worker, so the owner has the
    /// record's buffers and ports.
    fn message(&mut self, message: Serialized);

    /// An exception that the worker did not handle.
    fn error(&mut self, error: WorkerError);
}

/// The most errors of `error` listeners that wait for the end of one report
/// (a listener can call `reportError()` in a loop).
const MAX_NESTED_ERRORS: usize = 1000;

/// What the runtime of a worker has besides the state of a document.
pub(crate) struct WorkerScope {
    owner: Box<dyn WorkerOwner>,
    /// HTML "closing" flag.
    closing: bool,
    /// The errors that happened while the global was in error reporting mode.
    nested: Vec<WorkerError>,
}

impl WorkerScope {
    pub(crate) fn new(owner: Box<dyn WorkerOwner>) -> WorkerScope {
        WorkerScope {
            owner,
            closing: false,
            nested: Vec::new(),
        }
    }

    /// An error of an `error` listener: it waits for the end of the report
    /// that called the listener ([`WorkerScope::report`]).
    pub(crate) fn hold(&mut self, error: WorkerError) {
        if self.nested.len() < MAX_NESTED_ERRORS {
            self.nested.push(error);
        } else if self.nested.len() == MAX_NESTED_ERRORS {
            log::warn!(
                "the error listeners of a worker made more than {MAX_NESTED_ERRORS} errors in one report; the worker's owner does not get the rest"
            );
            // One over the limit: the warning comes once.
            self.nested.push(error);
        }
    }

    /// The end of a report: `error` if nothing handled it, then the errors
    /// of its listeners.
    pub(crate) fn report(&mut self, error: Option<WorkerError>) {
        for error in error.into_iter().chain(std::mem::take(&mut self.nested)) {
            self.owner.error(error);
        }
    }
}

/// Makes the realm 0 of a new runtime the realm of a worker named `name`
/// (the classes are registered).
pub(crate) fn install(
    rt: &mut Runtime,
    clock: DocumentClock,
    name: &str,
    scope: WorkerScope,
) -> VmResult<()> {
    g::create_interfaces::<WebState>(rt, 0, RealmTraits::DEDICATED_WORKER)?;
    g::init_dedicated_worker_global_scope::<WebState>(rt, 0, NOT_A_NODE)?;
    crate::state::add_worker(rt, clock)?;
    let state = state_mut(rt)?;
    name.clone_into(&mut state.doc.own_name);
    state.worker = Some(Box::new(scope));
    Ok(())
}

/// True if the runtime is the one of a worker.
#[inline]
pub(crate) fn is_worker(rt: &Runtime) -> bool {
    state(rt).is_ok_and(|s| s.worker.is_some())
}

/// True if the worker of the runtime called `close()`.
#[inline]
pub(crate) fn is_closing(rt: &Runtime) -> bool {
    state(rt).is_ok_and(|s| s.worker.as_ref().is_some_and(|w| w.closing))
}

/// `postMessage()`: the checks, the record and the transfer of HTML "message
/// port post message steps"; the record goes to the owner.
fn post_message(cx: &mut Cx<'_>, message: Value, transfer: &[Gc<Object>]) -> b::Result<()> {
    let record = crate::structured::serialize_for_transfer(cx.rt, message, transfer, None)?;
    crate::structured::detach_transfer(cx.rt, transfer)?;
    crate::message_port::abandon_ports(cx.rt, record.ports());
    if let Some(worker) = &mut state_mut(cx.rt)?.worker {
        worker.owner.message(record);
    }
    Ok(())
}

/// `importScripts(...urls)` (HTML "import scripts into worker global
/// scope"), up to the fetch.
fn import_scripts(cx: &mut Cx<'_>, urls: &[String]) -> b::Result<()> {
    let mut parsed = Vec::with_capacity(urls.len());
    for url in urls {
        parsed.push(engine_mut(cx.rt)?.parse_url(url).ok_or_else(|| {
            Exception::dom("SyntaxError", format!("The URL '{url}' is invalid."))
        })?);
    }
    match parsed.first() {
        Some(url) => Err(Exception::dom(
            "NetworkError",
            format!("The script at '{url}' failed to load."),
        )),
        None => Ok(()),
    }
}

impl g::worker_global_scope::WorkerGlobalScopeImpl for WebState {
    fn self_(_cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        Ok(this.object)
    }

    fn location(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(cx, |d| &mut d.location, g::WORKER_LOCATION, no_data)
    }

    fn navigator(cx: &mut Cx<'_>, _this: Platform) -> b::Result<Gc<Object>> {
        window_object(cx, |d| &mut d.navigator, g::WORKER_NAVIGATOR, no_data)
    }

    fn import_scripts(cx: &mut Cx<'_>, _this: Platform, urls: Vec<String>) -> b::Result<()> {
        import_scripts(cx, &urls)
    }

    // ----- WindowOrWorkerGlobalScope: the functions of `Window` -----

    fn origin(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as WindowImpl>::origin(cx, this)
    }

    fn performance(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        <Self as WindowImpl>::performance(cx, this)
    }

    fn crypto(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        <Self as WindowImpl>::crypto(cx, this)
    }

    fn report_error(cx: &mut Cx<'_>, this: Platform, e: Value) -> b::Result<()> {
        <Self as WindowImpl>::report_error(cx, this, e)
    }

    fn btoa(cx: &mut Cx<'_>, this: Platform, data: String) -> b::Result<String> {
        <Self as WindowImpl>::btoa(cx, this, data)
    }

    fn atob(cx: &mut Cx<'_>, this: Platform, data: String) -> b::Result<String> {
        <Self as WindowImpl>::atob(cx, this, data)
    }

    fn set_timeout(
        cx: &mut Cx<'_>,
        this: Platform,
        handler: DomStringOrFunction,
        timeout: i32,
        arguments: Vec<Value>,
    ) -> b::Result<i32> {
        <Self as WindowImpl>::set_timeout(cx, this, handler, timeout, arguments)
    }

    fn clear_timeout(cx: &mut Cx<'_>, this: Platform, id: i32) -> b::Result<()> {
        <Self as WindowImpl>::clear_timeout(cx, this, id)
    }

    fn set_interval(
        cx: &mut Cx<'_>,
        this: Platform,
        handler: DomStringOrFunction,
        timeout: i32,
        arguments: Vec<Value>,
    ) -> b::Result<i32> {
        <Self as WindowImpl>::set_interval(cx, this, handler, timeout, arguments)
    }

    fn clear_interval(cx: &mut Cx<'_>, this: Platform, id: i32) -> b::Result<()> {
        <Self as WindowImpl>::clear_interval(cx, this, id)
    }

    fn queue_microtask(cx: &mut Cx<'_>, this: Platform, callback: VoidFunction) -> b::Result<()> {
        <Self as WindowImpl>::queue_microtask(cx, this, callback)
    }

    fn structured_clone(
        cx: &mut Cx<'_>,
        this: Platform,
        value: Value,
        options: StructuredSerializeOptions,
    ) -> b::Result<Value> {
        <Self as WindowImpl>::structured_clone(cx, this, value, options)
    }

    fn fetch(
        cx: &mut Cx<'_>,
        this: Platform,
        input: Value,
        init: RequestInit,
    ) -> b::Result<Gc<Object>> {
        <Self as WindowImpl>::fetch(cx, this, input, init)
    }
}

impl g::dedicated_worker_global_scope::DedicatedWorkerGlobalScopeImpl for WebState {
    fn name(cx: &mut Cx<'_>, _this: Platform) -> b::Result<String> {
        Ok(state(cx.rt)?.doc.own_name.clone())
    }

    fn post_message_1(
        cx: &mut Cx<'_>,
        _this: Platform,
        message: Value,
        transfer: Vec<Gc<Object>>,
    ) -> b::Result<()> {
        post_message(cx, message, &transfer)
    }

    fn post_message_2(
        cx: &mut Cx<'_>,
        _this: Platform,
        message: Value,
        options: StructuredSerializeOptions,
    ) -> b::Result<()> {
        post_message(cx, message, &options.transfer)
    }

    /// `close()` (HTML "close a worker"): the owner of the runtime sees the
    /// flag (`ScriptRuntime::worker_closing`).
    fn close(cx: &mut Cx<'_>, _this: Platform) -> b::Result<()> {
        if let Some(worker) = &mut state_mut(cx.rt)?.worker {
            worker.closing = true;
        }
        Ok(())
    }
}

impl g::worker_location::WorkerLocationImpl for WebState {
    fn href(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::href(cx, this)
    }

    fn origin(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::origin(cx, this)
    }

    fn protocol(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::protocol(cx, this)
    }

    fn host(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::host(cx, this)
    }

    fn hostname(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::hostname(cx, this)
    }

    fn port(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::port(cx, this)
    }

    fn pathname(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::pathname(cx, this)
    }

    fn search(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::search(cx, this)
    }

    fn hash(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as LocationImpl>::hash(cx, this)
    }
}

impl g::worker_navigator::WorkerNavigatorImpl for WebState {
    fn connection(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        <Self as NavigatorImpl>::connection(cx, this)
    }

    fn device_memory(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        <Self as NavigatorImpl>::device_memory(cx, this)
    }

    fn hardware_concurrency(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        <Self as NavigatorImpl>::hardware_concurrency(cx, this)
    }

    fn app_code_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::app_code_name(cx, this)
    }

    fn app_name(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::app_name(cx, this)
    }

    fn app_version(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::app_version(cx, this)
    }

    fn platform(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::platform(cx, this)
    }

    fn product(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::product(cx, this)
    }

    fn user_agent(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::user_agent(cx, this)
    }

    fn language(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        <Self as NavigatorImpl>::language(cx, this)
    }

    fn languages(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<String>> {
        <Self as NavigatorImpl>::languages(cx, this)
    }

    fn on_line(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        <Self as NavigatorImpl>::on_line(cx, this)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::glue::realm_traits;
    use crate::bindings::{Exposure, GlobalKind};
    use crate::{ClockMode, PageClock, ScriptRuntime};

    struct Nobody;

    impl WorkerOwner for Nobody {
        fn message(&mut self, _message: Serialized) {}

        fn error(&mut self, _error: WorkerError) {}
    }

    /// The name of a class says nothing about the creation of its interface:
    /// each class of the list gets its interface in both kinds of realm (a
    /// wrapper that the bindings make needs a prototype, whether a script can
    /// name the interface or not), with the traits of the realm for its
    /// members.
    #[test]
    fn every_interface_can_be_created_in_every_realm() {
        let clock = || PageClock::new(ClockMode::Virtual, None);
        let page = ScriptRuntime::new(clock()).unwrap();
        let worker = ScriptRuntime::for_worker(clock(), "", Box::new(Nobody)).unwrap();
        for (mut runtime, traits, hidden) in [
            (page, RealmTraits::WINDOW, "WorkerLocation"),
            (worker, RealmTraits::DEDICATED_WORKER, "Node"),
        ] {
            let rt = &mut runtime.rt;
            assert_eq!(realm_traits::<WebState>(rt, 0).unwrap(), traits);
            assert_eq!(
                traits.allows(Exposure::WINDOW),
                traits.global == GlobalKind::Window
            );
            let mut seen_hidden = false;
            for global in g::GLOBALS {
                let interface = rt.interface_or_create(0, global.class).unwrap();
                assert_eq!(rt.interface(0, global.class), Some(interface));
                let object = rt.global(0).unwrap();
                let key = rt.key_from_str(global.name).unwrap();
                let own = rt.own_property_of(object, key).unwrap().is_some();
                assert_eq!(own, traits.allows(global.exposure), "{}", global.name);
                seen_hidden |= global.name == hidden && !own;
            }
            assert!(seen_hidden);
        }
    }
}
