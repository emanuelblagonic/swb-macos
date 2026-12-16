//! The global object of a dedicated worker (M22 step 3.1, ADR 0057 section
//! 3) against Chromium 148.
//!
//! Nothing in swb starts a worker yet, so the test is the owner: it runs the
//! probe cases of `tools/probes/worker-global.json`, `workers-hls.json` and
//! `web-workers.json` with two script runtimes on its thread and one virtual
//! clock. The page's runtime runs the script of the case. Its `Worker` is the
//! stand-in of swb, wrapped so that the test sees each constructor and each
//! message. The worker's runtime runs the script with a [`WorkerHost`]; what
//! it gives to its owner goes to the page as `message` and `error` events at
//! the `Worker` object. So each case gives the value that Chromium's page
//! gives; `tests/data/worker-global.json` has Chromium's values (docs/testing.md,
//! "The worker global").

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test program")]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use swb_engine::{Url, WorkerHost};
use swb_web::{
    ClockMode, DispatchTarget, Evaluation, EvaluationStart, EventInterface, JsonForm, PageClock,
    ScriptRuntime, Serialized, TrustedEvent, WorkerError, WorkerOwner,
};

mod common;
use common::on_page_thread;

/// The URL of the page of a case.
const PAGE: &str = "http://127.0.0.1:8000/case/page.html";

const PROBES: [&str; 3] = [
    include_str!("../../../tools/probes/worker-global.json"),
    include_str!("../../../tools/probes/workers-hls.json"),
    include_str!("../../../tools/probes/web-workers.json"),
];
const CHROMIUM: &str = include_str!("data/worker-global.json");

/// The own properties of Chromium's worker global that swb lacks: an API
/// that swb gets leaves the list.
const MISSING: &str = "\
    AsyncDisposableStack AudioData AudioDecoder AudioEncoder BackgroundFetchManager \
    BackgroundFetchRecord BackgroundFetchRegistration BroadcastChannel \
    ByteLengthQueuingStrategy CSSSkewX CSSSkewY Cache CacheStorage CanvasPattern \
    CloseEvent CompressionStream CountQueuingStrategy CreateMonitor CropTarget CryptoKey \
    DOMQuad DOMStringList DecompressionStream DisposableStack EncodedAudioChunk \
    EncodedVideoChunk EventSource FileList FileReaderSync FileSystemDirectoryHandle \
    FileSystemFileHandle FileSystemHandle FileSystemObserver FileSystemSyncAccessHandle \
    FileSystemWritableFileStream FontFace GPU GPUAdapter GPUAdapterInfo GPUBindGroup \
    GPUBindGroupLayout GPUBuffer GPUBufferUsage GPUCanvasContext GPUColorWrite \
    GPUCommandBuffer GPUCommandEncoder GPUCompilationInfo GPUCompilationMessage \
    GPUComputePassEncoder GPUComputePipeline GPUDevice GPUDeviceLostInfo GPUError \
    GPUExternalTexture GPUInternalError GPUMapMode GPUOutOfMemoryError GPUPipelineError \
    GPUPipelineLayout GPUQuerySet GPUQueue GPURenderBundle GPURenderBundleEncoder \
    GPURenderPassEncoder GPURenderPipeline GPUSampler GPUShaderModule GPUShaderStage \
    GPUSupportedFeatures GPUSupportedLimits GPUTexture GPUTextureUsage GPUTextureView \
    GPUUncapturedErrorEvent GPUValidationError HID HIDConnectionEvent HIDDevice \
    HIDInputReportEvent IDBCursor IDBCursorWithValue IDBDatabase IDBFactory IDBIndex \
    IDBKeyRange IDBObjectStore IDBOpenDBRequest IDBRecord IDBRequest IDBTransaction \
    IDBVersionChangeEvent IdleDetector ImageBitmap ImageBitmapRenderingContext \
    ImageDecoder ImageTrack ImageTrackList Lock LockManager MediaCapabilities \
    MediaSource MediaSourceHandle NavigationPreloadManager NavigatorUAData Notification \
    Observable OffscreenCanvas OffscreenCanvasRenderingContext2D Origin Path2D \
    PerformanceServerTiming PeriodicSyncManager PermissionStatus Permissions \
    PressureObserver PressureRecord PushManager PushSubscription PushSubscriptionOptions \
    QuotaExceededError RTCDataChannel RTCEncodedAudioFrame RTCEncodedVideoFrame \
    RTCRtpScriptTransformer RTCTransformEvent ReadableByteStreamController \
    ReadableStream ReadableStreamBYOBReader ReadableStreamBYOBRequest \
    ReadableStreamDefaultController ReadableStreamDefaultReader ReportBody \
    ReportingObserver RestrictionTarget Scheduler SecurityPolicyViolationEvent Serial \
    SerialPort ServiceWorkerRegistration SourceBuffer SourceBufferList StorageBucket \
    StorageBucketManager StorageManager Subscriber SubtleCrypto SuppressedError \
    SyncManager TaskController TaskPriorityChangeEvent TaskSignal Temporal \
    TextDecoderStream TextEncoderStream TextMetrics TransformStream \
    TransformStreamDefaultController TrustedHTML TrustedScript TrustedScriptURL \
    TrustedTypePolicy TrustedTypePolicyFactory URLPattern USB USBAlternateInterface \
    USBConfiguration USBConnectionEvent USBDevice USBEndpoint USBInTransferResult \
    USBInterface USBIsochronousInTransferPacket USBIsochronousInTransferResult \
    USBIsochronousOutTransferPacket USBIsochronousOutTransferResult USBOutTransferResult \
    UserActivation VideoColorSpace VideoDecoder VideoEncoder VideoFrame \
    WGSLLanguageFeatures WebAssembly WebGL2RenderingContext WebGLActiveInfo WebGLBuffer \
    WebGLContextEvent WebGLFramebuffer WebGLObject WebGLProgram WebGLQuery \
    WebGLRenderbuffer WebGLRenderingContext WebGLSampler WebGLShader \
    WebGLShaderPrecisionFormat WebGLSync WebGLTexture WebGLTransformFeedback \
    WebGLUniformLocation WebGLVertexArrayObject WebSocket WebSocketError WebSocketStream \
    WebTransport WebTransportBidirectionalStream WebTransportDatagramDuplexStream \
    WebTransportError WritableStream WritableStreamDefaultController \
    WritableStreamDefaultWriter cancelAnimationFrame onrtctransform \
    requestAnimationFrame webkitRequestFileSystem webkitRequestFileSystemSync \
    webkitResolveLocalFileSystemSyncURL webkitResolveLocalFileSystemURL";

/// The members of `WorkerGlobalScope.prototype` and `WorkerNavigator.prototype`
/// in Chromium that swb lacks, and the constants of `webkitRequestFileSystem`.
const MISSING_MEMBERS: &[(&str, &[&str])] = &[
    (
        "WorkerGlobalScope",
        &[
            "caches",
            "createImageBitmap",
            "crossOriginIsolated",
            "fonts",
            "indexedDB",
            // Step 4 of M22.
            "isSecureContext",
            "scheduler",
            "trustedTypes",
        ],
    ),
    ("DedicatedWorkerGlobalScope", &["PERSISTENT", "TEMPORARY"]),
    ("WorkerLocation", &[]),
    (
        "WorkerNavigator",
        &[
            "gpu",
            "hid",
            "locks",
            "mediaCapabilities",
            "permissions",
            "serial",
            "storage",
            "storageBuckets",
            "usb",
            "userAgentData",
        ],
    ),
];

/// Why a value departs: swb does not have the API.
const NO_API: &str = "the API is missing";

/// Where a value of swb departs from Chromium's: the case, the JSON pointer,
/// swb's value, and why.
const DEPARTURES: &[(&str, &str, &str, &str)] = &[
    (
        "worker-global-behaviour",
        "/1/performance/1",
        r#"["mark","measure"]"#,
        "swb records no resource entries",
    ),
    ("worker-global-scope", "/bc", "\"undefined\"", NO_API),
    ("worker-global-scope", "/caches", "\"undefined\"", NO_API),
    ("worker-global-scope", "/cib", "\"undefined\"", NO_API),
    ("worker-global-scope", "/ds", "\"undefined\"", NO_API),
    ("worker-global-scope", "/idb", "\"undefined\"", NO_API),
    ("worker-global-scope", "/isec", "null", "step 4 of M22"),
    ("worker-global-scope", "/off", "\"undefined\"", NO_API),
    ("worker-global-scope", "/rs", "\"undefined\"", NO_API),
    ("worker-global-scope", "/wasm", "\"undefined\"", NO_API),
    ("worker-global-scope", "/ws", "\"undefined\"", NO_API),
    (
        "timers-in-worker",
        "/0",
        "\"undefinedfunctionfunctionnumber\"",
        "no requestAnimationFrame in workers",
    ),
    (
        "worker-timers-and-microtasks",
        "/4",
        "\"nested8 fast\"",
        "eight timers of 0 ms take less than 1 ms of virtual time",
    ),
    (
        "worker-timers-and-microtasks",
        "/5",
        "\"timeout1\"",
        "as the entry before",
    ),
];

/// An entry of an array of Chromium's that swb does not have: the case, the
/// pointer of the array, the index, and why.
const ABSENT: &[(&str, &str, usize, &str)] = &[(
    "worker-global-errors",
    "/log",
    10,
    "rejectionhandled never fires (backlog, also in pages)",
)];

/// What the page's runtime runs before the script of a case: `Worker` and
/// `Blob` keep what the test needs, and `__deliver` is the owner's side of the
/// events of a worker.
const HARNESS: &str = r"
globalThis.__started = [];
globalThis.__workers = [];
globalThis.__sent = [];
(() => {
  const texts = new Map();
  const { createObjectURL } = URL;
  const parts = new WeakMap();
  globalThis.Blob = new Proxy(Blob, { construct(target, args, newTarget) {
    const blob = Reflect.construct(target, args, newTarget);
    parts.set(blob, args[0].join(''));
    return blob;
  } });
  URL.createObjectURL = (blob) => {
    const url = createObjectURL.call(URL, blob);
    texts.set(url, parts.get(blob));
    return url;
  };
  globalThis.Worker = new Proxy(Worker, { construct(target, args, newTarget) {
    const worker = Reflect.construct(target, args, newTarget);
    const number = __workers.push(worker) - 1;
    worker.postMessage = (message) => __sent.push([number, message]);
    const url = new URL(args[0], document.baseURI).href;
    __started.push([url, (args[1] || {}).name || '', texts.get(url)]);
    return worker;
  } });
  addEventListener('popstate', (event) => { __data = event.state; });
})();
var __data;
";

/// What the worker gave to its owner, in order.
enum Given {
    Message(Serialized),
    Error(WorkerError),
}

/// The owner of a worker: it keeps what it gets.
struct Owner(Rc<RefCell<Vec<Given>>>);

impl WorkerOwner for Owner {
    fn message(&mut self, message: Serialized) {
        self.0.borrow_mut().push(Given::Message(message));
    }

    fn error(&mut self, error: WorkerError) {
        self.0.borrow_mut().push(Given::Error(error));
    }
}

/// A worker that runs: its runtime and what it gave since the last look.
struct Running {
    runtime: ScriptRuntime,
    given: Rc<RefCell<Vec<Given>>>,
}

impl Running {
    /// The runtime of the worker of the script `url`, before the script.
    fn start(clock: &PageClock, url: &str, name: &str) -> Running {
        let given = Rc::default();
        let owner = Box::new(Owner(Rc::clone(&given)));
        let mut runtime = ScriptRuntime::for_worker(clock.clone(), name, owner).unwrap();
        let url = Url::parse(url).unwrap();
        let origin = url.origin();
        runtime.lend(Box::new(WorkerHost::new(url, origin)));
        Running { runtime, given }
    }

    fn eval(&mut self, source: &str) -> Value {
        evaluate(&mut self.runtime, source)
    }
}

fn evaluate(runtime: &mut ScriptRuntime, source: &str) -> Value {
    match runtime.evaluate(source, JsonForm::Strict) {
        Evaluation::Value(text) => serde_json::from_str(&text).unwrap(),
        Evaluation::Error(error) => panic!("{source}: {error}"),
    }
}

/// A worker runtime with a script that ran.
fn worker(script: &str) -> Running {
    let clock = PageClock::new(ClockMode::Virtual, None);
    let mut worker = Running::start(&clock, "http://a.test/w.js", "n");
    let _ = worker
        .runtime
        .run_classic_script(script, "http://a.test/w.js");
    worker
}

/// The messages and the errors that a worker gave, as text.
fn given(worker: &Running) -> Vec<String> {
    let given = worker.given.borrow();
    given
        .iter()
        .map(|given| match given {
            Given::Message(message) => format!("message of {} bytes", message.byte_size()),
            Given::Error(e) => format!("{} {}:{}:{}", e.message, e.filename, e.line, e.column),
        })
        .collect()
}

/// A probe case: the script of its page, its worker scripts and its query.
struct Case {
    page_script: String,
    resources: Value,
    query: String,
}

fn case(name: &str) -> Case {
    let case = PROBES
        .iter()
        .flat_map(|text| {
            let file: Value = serde_json::from_str(text).unwrap();
            file["cases"].as_array().unwrap().clone()
        })
        .find(|case| case["name"] == name)
        .unwrap_or_else(|| panic!("no probe case {name}"));
    let html = case["html"].as_str().unwrap();
    let (_, script) = html.split_once("<script>").unwrap();
    let (script, _) = script.split_once("</script>").unwrap();
    Case {
        page_script: script.to_owned(),
        resources: case["resources"].clone(),
        query: case["measure"][0]["js"].as_str().unwrap().to_owned(),
    }
}

/// Chromium's value of the query of a case.
fn chromium(name: &str) -> Value {
    let data: Value = serde_json::from_str(CHROMIUM).unwrap();
    let cases = data["cases"].as_array().unwrap();
    let case = cases.iter().find(|case| case["name"] == name).unwrap();
    case["results"][0]["value"].clone()
}

/// The value of the query of a case in swb.
fn swb(name: &str) -> Value {
    let case = case(name);
    let clock = PageClock::new(ClockMode::Virtual, None);
    let mut page = ScriptRuntime::new(clock.clone()).unwrap();
    let url = Url::parse(PAGE).unwrap();
    let origin = url.origin();
    page.lend(Box::new(WorkerHost::new(url, origin)));
    page.run_classic_script(HARNESS, PAGE).unwrap();
    page.run_classic_script(&case.page_script, PAGE).unwrap();
    let id = match page.start_evaluation(&case.query, JsonForm::Strict) {
        EvaluationStart::Pending(id) => id,
        EvaluationStart::Done(result) => panic!("{name}: {result:?}"),
    };
    let mut workers: Vec<Running> = Vec::new();
    loop {
        for started in evaluate(&mut page, "__started.splice(0)")
            .as_array()
            .unwrap()
        {
            let url = started[0].as_str().unwrap();
            let file = url.rsplit('/').next().unwrap();
            let script = started[2]
                .as_str()
                .or_else(|| case.resources[file]["text"].as_str())
                .unwrap();
            let mut worker = Running::start(&clock, url, started[1].as_str().unwrap());
            let _ = worker.runtime.run_classic_script(script, url);
            workers.push(worker);
        }
        for sent in evaluate(&mut page, "__sent.splice(0)").as_array().unwrap() {
            let worker = &mut workers[sent[0].as_u64().unwrap() as usize];
            worker.eval(&format!(
                "dispatchEvent(new MessageEvent('message', {{data: {}}}))",
                sent[1]
            ));
        }
        for (number, worker) in workers.iter_mut().enumerate() {
            for given in worker.given.take() {
                deliver(&mut page, number, given);
            }
        }
        if let Some(result) = page.poll_evaluation(id, JsonForm::Strict) {
            return match result {
                Evaluation::Value(text) => serde_json::from_str(&text).unwrap(),
                Evaluation::Error(error) => panic!("{name}: {error}"),
            };
        }
        let mut ran = page.run_due_tasks(Duration::from_secs(1));
        for worker in &mut workers {
            ran += worker.runtime.run_due_tasks(Duration::from_secs(1));
        }
        if ran == 0 {
            let next = workers
                .iter()
                .map(|worker| &worker.runtime)
                .chain([&page])
                .filter_map(ScriptRuntime::next_task_time)
                .min_by(f64::total_cmp)
                .unwrap_or_else(|| panic!("{name}: nothing left to run"));
            clock.advance_to(next);
        }
    }
}

/// Fires the event of `given` at the `Worker` object `number` of the page.
fn deliver(page: &mut ScriptRuntime, number: usize, given: Given) {
    let event = match given {
        Given::Message(record) => {
            // The way to give a record to a script from outside: a session
            // history entry.
            let mut event = TrustedEvent::new("popstate");
            event.interface = EventInterface::PopState {
                state: Some(Rc::new(record)),
            };
            page.dispatch_event(DispatchTarget::Window, &event).unwrap();
            "new MessageEvent('message', {data: __data})".to_owned()
        }
        Given::Error(error) => format!(
            "new ErrorEvent('error', {})",
            json!({
                "message": error.message, "filename": error.filename,
                "lineno": error.line, "colno": error.column, "cancelable": true,
            })
        ),
    };
    evaluate(page, &format!("__workers[{number}].dispatchEvent({event})"));
}

/// The differences between two values, as `pointer: Chromium's | swb's`.
fn differences(pointer: &str, chromium: &Value, swb: &Value, out: &mut Vec<(String, String)>) {
    let null = Value::Null;
    match (chromium, swb) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let pointer = format!("{pointer}/{key}");
                let (a, b) = (a.get(key).unwrap_or(&null), b.get(key).unwrap_or(&null));
                differences(&pointer, a, b, out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                differences(&format!("{pointer}/{i}"), a, b, out);
            }
        }
        // `1` and `1.0` are one number.
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => {}
        (a, b) if a == b => {}
        (a, b) => out.push((pointer.to_owned(), format!("{a} | {b}"))),
    }
}

/// Runs the cases and compares each value with Chromium's; the differences
/// must be the [`DEPARTURES`] and [`ABSENT`].
fn compare(names: &'static [&'static str]) {
    on_page_thread(move || {
        let mut failures = Vec::new();
        for name in names {
            let (mut chromium, swb) = (chromium(name), swb(name));
            for (case, pointer, index, _) in ABSENT {
                if case == name {
                    let list = chromium.pointer_mut(pointer).unwrap();
                    list.as_array_mut().unwrap().remove(*index);
                }
            }
            let mut found = Vec::new();
            differences("", &chromium, &swb, &mut found);
            for (case, pointer, value, _) in DEPARTURES {
                if case != name {
                    continue;
                }
                let before = found.len();
                found.retain(|(at, _)| at != pointer);
                let now = swb.pointer(pointer).unwrap_or(&Value::Null).to_string();
                if before == found.len() || now != *value {
                    failures.push(format!("{name}{pointer}: the departure is now {now}"));
                }
            }
            failures.extend(found.iter().map(|(at, d)| format!("{name}{at}: {d}")));
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// The strings of a JSON array.
fn strings(value: &Value) -> Vec<String> {
    let values = value.as_array().unwrap().iter();
    values.map(|v| v.as_str().unwrap().to_owned()).collect()
}

/// The entries `[name, flags]` of a list of properties, by name.
fn properties(value: &Value) -> BTreeMap<String, String> {
    let entries = value.as_array().unwrap().iter().map(strings);
    entries.map(|e| (e[0].clone(), e[1].clone())).collect()
}

/// Compares the properties of swb with Chromium's: each has Chromium's flags,
/// and those that swb lacks are exactly `missing`.
fn check_properties(what: &str, chromium: &Value, swb: &Value, missing: &[&str]) {
    let (chromium, swb) = (properties(chromium), properties(swb));
    for (name, flags) in &swb {
        assert_eq!(Some(flags), chromium.get(name), "{what}: {name}");
    }
    let lacks: BTreeSet<&str> = chromium
        .keys()
        .filter(|name| !swb.contains_key(*name))
        .map(String::as_str)
        .collect();
    assert_eq!(lacks, missing.iter().copied().collect(), "{what}");
}

#[test]
fn the_own_properties_of_the_global() {
    on_page_thread(|| {
        let name = "worker-global-own-properties";
        let missing: Vec<&str> = MISSING.split_whitespace().collect();
        check_properties(name, &chromium(name), &swb(name), &missing);

        // The case of the survey counts the same names.
        let name = "worker-own-property-names";
        let (chromium, swb) = (chromium(name), swb(name));
        assert_eq!(chromium["chain"], swb["chain"]);
        let count = |value: &Value| value["count"].as_u64().unwrap() as usize;
        assert_eq!(count(&swb) + missing.len(), count(&chromium));
        assert_eq!(strings(&swb["proto"]), ["constructor"]);
    });
}

#[test]
fn the_members_of_the_prototypes() {
    on_page_thread(|| {
        let name = "worker-global-prototypes";
        let (chromium, swb) = (chromium(name), swb(name));
        for (interface, missing) in MISSING_MEMBERS {
            check_properties(interface, &chromium[interface], &swb[interface], missing);
        }
    });
}

/// No interface has a member that Chromium's worker does not have: the
/// members for a window only are absent.
#[test]
fn the_members_of_the_interfaces() {
    on_page_thread(|| {
        let name = "worker-interface-members";
        let (chromium, swb) = (chromium(name), swb(name));
        let mut extra = Vec::new();
        for (interface, swb) in swb.as_object().unwrap() {
            let chromium = &chromium[interface];
            // The name, the length and the parent of the interface object.
            assert_eq!(
                swb.as_array().unwrap()[2..],
                chromium.as_array().unwrap()[2..],
                "{interface}"
            );
            for part in [0, 1] {
                if swb[part].is_null() {
                    continue;
                }
                let known = strings(&chromium[part]);
                let names = strings(&swb[part]).into_iter();
                extra.extend(
                    names
                        .filter(|name| !known.contains(name))
                        .map(|name| format!("{interface}.{name}")),
                );
            }
        }
        assert!(extra.is_empty(), "{extra:?}");
    });
}

#[test]
fn the_members_of_the_global_in_the_survey() {
    on_page_thread(|| {
        let name = "worker-global-members";
        let (chromium, swb) = (chromium(name), swb(name));
        // What swb lacks besides is in the lists of missing names, and
        // what Chromium lacks swb lacks too.
        let absent = strings(&swb["absent"]);
        for name in strings(&chromium["absent"]) {
            assert!(absent.contains(&name), "{name}");
        }
        for name in &absent {
            let listed = MISSING.split_whitespace().any(|n| n == name)
                || MISSING_MEMBERS[0].1.contains(&name.as_str())
                || strings(&chromium["absent"]).contains(name);
            assert!(listed, "{name}");
        }
        let (chromium, swb) = (&chromium["info"], &swb["info"]);
        for (key, value) in chromium.as_object().unwrap() {
            match key.as_str() {
                // Step 4 of M22, and the console has five methods.
                "isSecure" | "coi" | "consoleKeys" => {}
                "crypto" => assert_eq!(swb[key]["random"], value["random"]),
                "nav" => {
                    for (member, value) in value.as_object().unwrap() {
                        if member != "keys" {
                            assert_eq!(&swb[key][member], value, "{member}");
                        }
                    }
                }
                _ => assert_eq!(&swb[key], value, "{key}"),
            }
        }
    });
}

#[test]
fn the_behaviour_of_the_global() {
    compare(&["worker-global-behaviour", "worker-global-scope"]);
}

#[test]
fn uncaught_errors_and_rejections() {
    compare(&["worker-global-errors"]);
}

#[test]
fn close_ends_the_tasks() {
    compare(&["worker-close-order"]);
}

/// The timers of a worker have no minimum of 4 ms from the sixth level on.
#[test]
fn timers() {
    compare(&["timers-in-worker", "worker-timers-and-microtasks"]);
}

#[test]
fn messages_in_both_directions() {
    compare(&["worker-properties-and-events"]);
}

#[test]
fn the_owner_sees_the_end_of_a_worker() {
    on_page_thread(|| {
        let mut closed = worker("setTimeout(() => postMessage(1), 5);");
        assert!(!closed.runtime.worker_closing());
        assert!(closed.runtime.next_task_time().is_some());
        closed.eval("close(); postMessage(2)");
        assert!(closed.runtime.worker_closing());
        assert_eq!(closed.runtime.next_task_time(), None);
        assert_eq!(closed.runtime.next_task_key(), None);
        closed.runtime.clock().advance_to(100.0);
        assert_eq!(closed.runtime.run_due_tasks(Duration::from_secs(1)), 0);
        let again = closed.runtime.run_classic_script("postMessage(3)", "x");
        assert!(again.is_err());
        assert_eq!(given(&closed).len(), 1);
    });
}

#[test]
fn a_script_that_does_not_compile_gives_an_error() {
    on_page_thread(|| {
        let worker = worker("var a = 1;\n  let b = ;");
        assert_eq!(
            given(&worker),
            ["Uncaught SyntaxError: Unexpected token ';' http://a.test/w.js:2:11"]
        );
    });
}

/// The errors that `error` listeners make in a loop do not fill the memory.
#[test]
fn errors_of_error_listeners_have_a_limit() {
    on_page_thread(|| {
        let worker = worker(
            "onerror = () => { for (let i = 0; i < 5000; i++) reportError(i); }; throw 'first';",
        );
        let given = given(&worker);
        assert!(given[0].starts_with("Uncaught first"), "{}", given[0]);
        assert!(given[1].starts_with("Uncaught 0"), "{}", given[1]);
        assert!(given.len() < 1100, "{}", given.len());
    });
}

/// The owner gets the error whose `error` listener the time limit ended, and the
/// error that the listener made before, in this order.
#[test]
fn an_error_whose_listener_is_stopped_reaches_the_owner() {
    on_page_thread(|| {
        let clock = PageClock::new(ClockMode::Virtual, None);
        let url = "http://a.test/w.js";
        let mut worker = Running::start(&clock, url, "n");
        worker.runtime.set_time_limit(Duration::from_millis(200));
        let _ = worker.runtime.run_classic_script(
            "onerror = () => { reportError('second'); for (;;); }; throw 'first';",
            url,
        );
        let errors = given(&worker);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].starts_with("Uncaught first"), "{errors:?}");
        assert!(errors[1].starts_with("Uncaught second"), "{errors:?}");
        // Nothing is left for the next report.
        worker.runtime.set_time_limit(Duration::from_secs(5));
        let _ = worker
            .runtime
            .run_classic_script("onerror = null; throw 'third';", url);
        let errors = given(&worker);
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors[2].starts_with("Uncaught third"), "{errors:?}");
    });
}

/// Until workers have the network, requests fail as without a connection.
#[test]
fn requests_fail_without_network() {
    on_page_thread(|| {
        let mut worker = worker("");
        assert_eq!(
            worker.eval("fetch('a.txt').catch(String)"),
            "TypeError: Failed to fetch"
        );
        assert_eq!(
            worker.eval("new Promise((done) => { const x = new XMLHttpRequest(); x.open('GET', 'a.txt'); x.onloadend = () => done('loadend'); x.onerror = () => done('error ' + x.status); x.send(); })"),
            "error 0"
        );
        // A Blob URL needs no network.
        assert_eq!(
            worker.eval("fetch(URL.createObjectURL(new Blob(['abc']))).then((r) => r.text())"),
            "abc"
        );
    });
}

/// A worker of a Blob URL has the origin of the page; one of a `data:` URL
/// an opaque one. Neither URL is a base for relative ones.
#[test]
fn urls_without_a_path() {
    on_page_thread(|| {
        let clock = PageClock::new(ClockMode::Virtual, None);
        for (url, origin) in [
            ("blob:http://a.test/8d8e6d2e", "http://a.test"),
            ("data:text/javascript,1", "null"),
        ] {
            let mut worker = Running::start(&clock, url, "");
            assert_eq!(worker.eval("origin"), origin);
            assert_eq!(worker.eval("location.href"), url);
            assert_eq!(
                worker.eval("try { importScripts('a.js') } catch (e) { e.name }"),
                "SyntaxError"
            );
        }
    });
}

/// The objects of the global stay the same over a collection.
#[test]
fn the_objects_of_the_global_live_as_long_as_it() {
    on_page_thread(|| {
        let mut worker = worker(
            "location.x = 1; navigator.x = 2; performance.x = 3; crypto.x = 4; onmessage = () => {}; onmessage.x = 5;",
        );
        worker.runtime.collect();
        assert_eq!(
            worker.eval("[location.x, navigator.x, performance.x, crypto.x, onmessage.x]"),
            json!([1, 2, 3, 4, 5])
        );
    });
}
