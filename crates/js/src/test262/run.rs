//! Planning and running one test: which tests to skip, how to judge the
//! result of a run, and the test groups of the scores file.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use swb_js::{ScriptError, TimeZone};
use swb_js_syntax::messages::NOT_SUPPORTED;

use super::meta::Meta;
use crate::shell::loader::ModuleFailure;
use crate::shell::{self, Options};

/// Host features that the shell does not have. `new SharedArrayBuffer`:
/// Chromium 148 has none on a normal page (a page needs cross-origin
/// isolation), and tests that make one without the feature tag
/// `SharedArrayBuffer` cannot pass.
const HOST_USES: &[&str] = &["$262.createRealm", "$262.agent", "new SharedArrayBuffer"];

/// The harness files that tests may include besides `sta.js` and
/// `assert.js` (which every test gets). A test that includes another file
/// is skipped.
pub(crate) const HARNESS_INCLUDES: &[&str] = &[
    "propertyHelper.js",
    "compareArray.js",
    "isConstructor.js",
    "fnGlobalObject.js",
    "nans.js",
    "decimalToHexString.js",
    "nativeErrors.js",
    "asyncHelpers.js",
    "promiseHelper.js",
    "regExpUtils.js",
    "compareIterator.js",
    "proxyTrapsHelper.js",
    "detachArrayBuffer.js",
    "byteConversionValues.js",
    "testTypedArray.js",
    "resizableArrayBufferUtils.js",
    "testAtomics.js",
    "assertRelativeDateMs.js",
    "dateConstants.js",
];

/// The local time zone of the test262 runs: the rule of the US Eastern
/// zone (UTC-5, summer time UTC-4 from the second Sunday in March to the
/// first Sunday in November, for every year). A rule needs no time zone
/// database, so the scores do not depend on the machine; it has summer
/// time, so the tests of the local time functions see offsets that
/// change (ADR 0027).
pub(crate) const TEST_ZONE: &str = "EST5EDT,M3.2.0,M11.1.0";

/// The zone [`TEST_ZONE`].
fn test_zone() -> TimeZone {
    TimeZone::from_spec(TEST_ZONE).expect("TEST_ZONE is a valid POSIX zone rule")
}

/// The harness file of the tests with the flag `async`: `$DONE` prints
/// `Test262:AsyncTestComplete` or `Test262:AsyncTestFailure:...` with
/// `print` (test262's INTERPRETING.md).
pub(crate) const ASYNC_HARNESS: &str = "doneprintHandle.js";

/// The line that an async test prints when it passes.
const ASYNC_COMPLETE: &str = "Test262:AsyncTestComplete";

/// The start of the line that an async test prints when it fails.
const ASYNC_FAILURE: &str = "Test262:AsyncTestFailure:";

/// What to do with a test.
#[derive(Debug, PartialEq)]
pub(crate) enum Plan {
    /// Not run, for this reason.
    Skip(String),
    /// Run in these modes.
    Run { sloppy: bool, strict: bool },
    /// Run once as a module (the flag `module`; ADR 0034 section 7).
    Module,
}

/// Decides whether and how a test runs (the skip rules).
pub(crate) fn plan(meta: &Meta, source: &str, features: &BTreeSet<String>) -> Plan {
    let has = |flag: &str| meta.flags.iter().any(|f| f == flag);
    if has("CanBlockIsTrue") {
        return Plan::Skip("flag CanBlockIsTrue".to_owned());
    }
    if let Some(other) = meta.includes.iter().find(|name| {
        !matches!(name.as_str(), "assert.js" | "sta.js")
            && !HARNESS_INCLUDES.contains(&name.as_str())
    }) {
        return Plan::Skip(format!("include {other}"));
    }
    if let Some(feature) = meta.features.iter().find(|f| !features.contains(*f)) {
        return Plan::Skip(format!("feature {feature}"));
    }
    if let Some(host) = HOST_USES.iter().find(|name| source.contains(*name)) {
        return Plan::Skip(format!("host {host}"));
    }
    if has("module") {
        return Plan::Module;
    }
    // Only a module graph has a resolution phase.
    if meta
        .negative
        .as_ref()
        .is_some_and(|n| n.phase == "resolution")
    {
        return Plan::Skip("phase resolution".to_owned());
    }
    let (sloppy, strict) = if has("raw") || has("noStrict") {
        (true, false)
    } else if has("onlyStrict") {
        (false, true)
    } else {
        (true, true)
    };
    Plan::Run { sloppy, strict }
}

/// The result of one test (all of its modes).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    Pass,
    Fail(String),
    /// The compiler rejected a construct with "not supported yet".
    Unsupported(String),
    Skipped(String),
}

/// The limits of one run.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) time: Duration,
    pub(crate) heap: usize,
    /// The GC stress mode (`HeapConfig::stress`).
    pub(crate) stress: bool,
    /// Every function compiles with its script (ADR 0054).
    pub(crate) eager: bool,
}

/// Runs one test in one mode. With its file, `import()` in the test loads
/// files relative to it, inside the test262 directory.
pub(crate) fn run_mode(
    harness: &str,
    meta: &Meta,
    (source, file): (&str, Option<TestFile<'_>>),
    strict: bool,
    limits: Limits,
) -> Status {
    let raw = meta.flags.iter().any(|f| f == "raw");
    let mut text = String::new();
    if strict {
        text.push_str("\"use strict\";\n");
    }
    if !raw {
        text.push_str(harness);
        text.push('\n');
    }
    text.push_str(source);
    let options = Options {
        heap_limit: Some(limits.heap),
        stress: limits.stress,
        eager: limits.eager,
        time_limit: Some(limits.time),
        time_zone: Some(test_zone()),
        now: None,
    };
    let printed = Rc::new(std::cell::RefCell::new(Vec::<u8>::new()));
    let sink: shell::Output = printed.clone();
    let mut rt = match shell::new_runtime(&options, sink) {
        Ok(rt) => rt,
        Err(error) => return Status::Fail(format!("runtime: {error}")),
    };
    let path = file.map(|file| file.dir.join(file.path));
    let script_file = path.as_deref().zip(file.map(|file| file.dir));
    let result = shell::run(&mut rt, &options, (&text, ""), script_file);
    // test262 does not fail a test for a rejection without a handler.
    drop(rt.take_unhandled_rejections());
    let status = judge(&rt, meta, result.map(|_| ()));
    if status == Status::Pass && meta.flags.iter().any(|f| f == "async") && meta.negative.is_none()
    {
        return judge_async(&String::from_utf8_lossy(&printed.borrow()));
    }
    status
}

/// Runs a module test (the flag `module`, test262's INTERPRETING.md): the
/// harness as a classic script, then the test file as the root of a module
/// graph whose requests are files relative to the requesting module,
/// inside the test262 directory (ADR 0034 section 7).
fn run_module_mode(
    harness: &str,
    meta: &Meta,
    source: &str,
    file: TestFile<'_>,
    limits: Limits,
) -> Status {
    let options = Options {
        heap_limit: Some(limits.heap),
        stress: limits.stress,
        eager: limits.eager,
        time_limit: Some(limits.time),
        time_zone: Some(test_zone()),
        now: None,
    };
    let printed = Rc::new(std::cell::RefCell::new(Vec::<u8>::new()));
    let sink: shell::Output = printed.clone();
    let mut rt = match shell::new_runtime(&options, sink) {
        Ok(rt) => rt,
        Err(error) => return Status::Fail(format!("runtime: {error}")),
    };
    if let Err(error) = shell::run(&mut rt, &options, (harness, ""), None) {
        return Status::Fail(format!("harness: {error}"));
    }
    let path = file.dir.join(file.path);
    let result = shell::run_module_in(&mut rt, &options, file.dir, &path, source);
    drop(rt.take_unhandled_rejections());
    let status = judge_module(&rt, meta, result);
    if status == Status::Pass && meta.flags.iter().any(|f| f == "async") && meta.negative.is_none()
    {
        return judge_async(&String::from_utf8_lossy(&printed.borrow()));
    }
    status
}

/// Compares the result of a module run with the expectation of the test:
/// a negative test passes when the step of its phase (`parse` for the
/// root, `resolution` for the loads and the link, `runtime` for the
/// evaluation) fails with its error type.
fn judge_module(rt: &swb_js::Runtime, meta: &Meta, result: Result<(), ModuleFailure>) -> Status {
    let error_name = |value| rt.constructor_name(value);
    let error_text = |value| normalise(&format!("Uncaught {}", rt.error_report(value)));
    if let Err(ModuleFailure::Resolution(value) | ModuleFailure::Runtime(value)) = &result
        && rt.error_report(*value).contains(NOT_SUPPORTED)
    {
        return Status::Unsupported(rt.error_report(*value));
    }
    let failure = match result {
        Ok(()) => None,
        Err(ModuleFailure::Parse(error)) => return judge(rt, meta, Err(error)),
        // An error of `run_jobs` or of the finalization is a failure of the
        // runner, never the pass of a negative test.
        Err(ModuleFailure::Other(error)) => {
            return match judge(rt, meta, Err(error)) {
                Status::Pass => Status::Fail("an error of the module run, not a negative".into()),
                other => other,
            };
        }
        Err(ModuleFailure::Resolution(value)) => Some(("resolution", value)),
        Err(ModuleFailure::Runtime(value)) => Some(("runtime", value)),
        // A promise that is still pending after the jobs is a failure,
        // unless an async test reports its end with `$DONE` (judged
        // later). A negative test fails below: it did not complete with
        // the error.
        Err(ModuleFailure::Pending) => {
            if meta.negative.is_none() && !meta.flags.iter().any(|f| f == "async") {
                return Status::Fail("the evaluation is still pending after the jobs".into());
            }
            None
        }
    };
    match (&meta.negative, failure) {
        (None, None) => Status::Pass,
        (None, Some((_, value))) => Status::Fail(error_text(value)),
        (Some(negative), None) => Status::Fail(format!(
            "expected {} in phase {}, but the test completed",
            negative.kind, negative.phase
        )),
        (Some(negative), Some((phase, value))) => {
            if negative.phase == phase && error_name(value) == negative.kind {
                Status::Pass
            } else {
                Status::Fail(format!(
                    "expected {} in phase {}, got in phase {phase}: {}",
                    negative.kind,
                    negative.phase,
                    error_text(value)
                ))
            }
        }
    }
}

/// The result of an async test that ran without an uncaught error: what
/// `$DONE` printed (test262's INTERPRETING.md, "flags: async").
fn judge_async(printed: &str) -> Status {
    if let Some(line) = printed.lines().find(|line| line.starts_with(ASYNC_FAILURE)) {
        return Status::Fail(normalise(line));
    }
    if printed.lines().any(|line| line == ASYNC_COMPLETE) {
        Status::Pass
    } else {
        Status::Fail("the async test did not call $DONE".to_owned())
    }
}

/// Compares the result of a run with the expectation of the test.
fn judge(rt: &swb_js::Runtime, meta: &Meta, result: Result<(), ScriptError>) -> Status {
    // The engine announces missing features with "not supported yet", as a
    // compile error or as a thrown error (the `Function` constructor).
    if let Err(ScriptError::Compile { message, .. } | ScriptError::Uncaught { message, .. }) =
        &result
        && message.contains(NOT_SUPPORTED)
    {
        return Status::Unsupported(message.clone());
    }
    let Some(negative) = &meta.negative else {
        return match result {
            Ok(()) => Status::Pass,
            Err(error) => Status::Fail(failure_text(rt, &error)),
        };
    };
    match (negative.phase.as_str(), result) {
        (_, Ok(())) => Status::Fail(format!(
            "expected {} in phase {}, but the test completed",
            negative.kind, negative.phase
        )),
        ("parse" | "early", Err(ScriptError::Compile { kind, message, .. })) => {
            if kind.name() == negative.kind {
                Status::Pass
            } else {
                Status::Fail(format!(
                    "expected {}, got {kind:?}: {message}",
                    negative.kind
                ))
            }
        }
        ("runtime", Err(error @ ScriptError::Uncaught { .. })) => {
            let name = rt.constructor_name(rt.last_value());
            if name == negative.kind {
                Status::Pass
            } else {
                Status::Fail(format!(
                    "expected {} at run time, got: {}",
                    negative.kind,
                    failure_text(rt, &error)
                ))
            }
        }
        (phase, Err(error)) => Status::Fail(format!(
            "expected {} in phase {phase}, got: {}",
            negative.kind,
            failure_text(rt, &error)
        )),
    }
}

/// The text of an unexpected error, normalised so that failures group:
/// the constructor of the thrown value is the first word, and the
/// operands of assertion messages (`«...»`) are removed.
fn failure_text(rt: &swb_js::Runtime, error: &ScriptError) -> String {
    let text = match error {
        ScriptError::Uncaught { message, name, .. } => {
            let ctor = rt.constructor_name(rt.last_value());
            let name = if ctor.is_empty() { name } else { &ctor };
            if name.is_empty() {
                // A thrown primitive has no name.
                format!("Uncaught {message}")
            } else {
                format!("Uncaught {name}: {message}")
            }
        }
        other => other.to_string(),
    };
    normalise(&text)
}

fn normalise(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '«' => {
                depth += 1;
                out.push('«');
            }
            '»' => {
                depth = (depth - 1).max(0);
                out.push('…');
                out.push('»');
            }
            _ if depth > 0 => {}
            '\n' => out.push(' '),
            _ => out.push(c),
        }
    }
    out.chars().take(110).collect()
}

/// The file of a test: the test262 directory (which module requests may
/// not leave) and the test's path in it.
#[derive(Clone, Copy)]
pub(crate) struct TestFile<'a> {
    pub(crate) dir: &'a Path,
    pub(crate) path: &'a str,
}

/// Runs a test in all of its modes on this thread; a panic is a failure.
/// A module test needs its file (`file`), for the requests of its graph.
pub(crate) fn run_test(
    harness: &str,
    meta: &Meta,
    source: &str,
    subset_features: &BTreeSet<String>,
    limits: Limits,
    file: Option<TestFile<'_>>,
) -> Vec<(&'static str, Status)> {
    let (sloppy, strict) = match plan(meta, source, subset_features) {
        Plan::Skip(reason) => return vec![("-", Status::Skipped(reason))],
        Plan::Run { sloppy, strict } => (sloppy, strict),
        Plan::Module => {
            let Some(file) = file else {
                return vec![(
                    "module",
                    Status::Fail("a module test without its file".to_owned()),
                )];
            };
            let status = catch_unwind(AssertUnwindSafe(|| {
                run_module_mode(harness, meta, source, file, limits)
            }))
            .unwrap_or_else(|_| Status::Fail("panic".to_owned()));
            return vec![("module", status)];
        }
    };
    let mut results = Vec::new();
    for (enabled, label, flag) in [(sloppy, "sloppy", false), (strict, "strict", true)] {
        if !enabled {
            continue;
        }
        let status = catch_unwind(AssertUnwindSafe(|| {
            run_mode(harness, meta, (source, file), flag, limits)
        }))
        .unwrap_or_else(|_| Status::Fail("panic".to_owned()));
        results.push((label, status));
    }
    results
}

/// Combines the modes of a test: any failure, then any unsupported
/// construct, then a pass.
pub(crate) fn combine(results: &[(&'static str, Status)]) -> Status {
    let mut unsupported = None;
    for (mode, status) in results {
        match status {
            Status::Fail(message) => return Status::Fail(format!("[{mode}] {message}")),
            Status::Unsupported(_) if unsupported.is_none() => unsupported = Some(status.clone()),
            Status::Skipped(_) => return status.clone(),
            _ => {}
        }
    }
    unsupported.unwrap_or(Status::Pass)
}

/// The group of a test path: the first four components of its directory
/// (three for `test/built-ins/` and `test/intl402/`, whose third component
/// is the built-in).
pub(crate) fn group_of(path: &str) -> String {
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let depth = if dir.starts_with("test/built-ins/") || dir.starts_with("test/intl402/") {
        3
    } else {
        4
    };
    dir.split('/').take(depth).collect::<Vec<_>>().join("/")
}

/// Collects the `*.js` tests (not fixtures) below `root`, sorted.
pub(super) fn collect_tests(base: &Path, rel: &str, out: &mut Vec<String>) {
    let path = base.join(rel);
    if path.is_file() {
        out.push(rel.to_owned());
        return;
    }
    let Ok(entries) = std::fs::read_dir(&path) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let child = format!("{}/{name}", rel.trim_end_matches('/'));
        if base.join(&child).is_dir() {
            collect_tests(base, &child, out);
        } else if Path::new(&name).extension().is_some_and(|e| e == "js")
            && !name.contains("_FIXTURE")
        {
            out.push(child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::time::Duration;

    use super::super::meta::parse_meta;

    const LIMITS: Limits = Limits {
        time: Duration::from_millis(5_000),
        heap: 128 << 20,
        stress: false,
        eager: false,
    };

    fn features(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn skip_rules() {
        let all = features(&["ok"]);
        let skip = |front: &str, body: &str| plan(&parse_meta(front), body, &all);
        assert_eq!(skip("/*---\nflags: [module]\n---*/", ""), Plan::Module);
        // A resolution phase is for modules only.
        let resolution = "/*---\nnegative:\n  phase: resolution\n  type: SyntaxError\n---*/";
        assert_eq!(skip(resolution, ""), Plan::Skip("phase resolution".into()));
        assert_eq!(
            skip(
                "/*---\nnegative:\n  phase: resolution\n  type: SyntaxError\nflags: [module]\n---*/",
                ""
            ),
            Plan::Module
        );
        assert_eq!(
            skip("/*---\nflags: [CanBlockIsTrue]\n---*/", ""),
            Plan::Skip("flag CanBlockIsTrue".into())
        );
        assert_eq!(
            skip("/*---\nincludes: [atomicsHelper.js]\n---*/", ""),
            Plan::Skip("include atomicsHelper.js".into())
        );
        assert_eq!(
            skip("/*---\nincludes: [propertyHelper.js, nans.js]\n---*/", ""),
            Plan::Run {
                sloppy: true,
                strict: true
            }
        );
        assert_eq!(
            skip("/*---\nfeatures: [ok, other]\n---*/", ""),
            Plan::Skip("feature other".into())
        );
        assert_eq!(
            skip("/*---\n---*/", "$262.createRealm();"),
            Plan::Skip("host $262.createRealm".into())
        );
        assert_eq!(
            skip("/*---\n---*/", "var b = new SharedArrayBuffer(8);"),
            Plan::Skip("host new SharedArrayBuffer".into())
        );
        assert_eq!(
            skip("/*---\n---*/", "var b = new ArrayBuffer(8);"),
            Plan::Run {
                sloppy: true,
                strict: true
            }
        );
        assert_eq!(
            skip(
                "/*---\nincludes: [assert.js, sta.js]\nfeatures: [ok]\n---*/",
                ""
            ),
            Plan::Run {
                sloppy: true,
                strict: true
            }
        );
    }

    #[test]
    fn mode_flags() {
        let none = BTreeSet::new();
        let run = |flag: &str| {
            plan(
                &parse_meta(&format!("/*---\nflags: [{flag}]\n---*/")),
                "",
                &none,
            )
        };
        assert_eq!(
            run("onlyStrict"),
            Plan::Run {
                sloppy: false,
                strict: true
            }
        );
        assert_eq!(
            run("noStrict"),
            Plan::Run {
                sloppy: true,
                strict: false
            }
        );
        assert_eq!(
            run("raw"),
            Plan::Run {
                sloppy: true,
                strict: false
            }
        );
    }

    #[test]
    fn groups_use_four_components() {
        assert_eq!(
            group_of("test/language/expressions/addition/a.js"),
            "test/language/expressions/addition"
        );
        assert_eq!(
            group_of("test/language/statements/class/elements/a.js"),
            "test/language/statements/class"
        );
        assert_eq!(group_of("test/language/asi/a.js"), "test/language/asi");
        assert_eq!(
            group_of("test/built-ins/Array/prototype/map/a.js"),
            "test/built-ins/Array"
        );
    }

    const HARNESS: &str = "function Test262Error(m) { this.message = m; }\n\
        function check(c) { if (c !== true) throw new Test262Error('failed'); }";

    fn run(front: &str, body: &str) -> Vec<(&'static str, Status)> {
        let source = format!("{front}\n{body}");
        run_test(
            HARNESS,
            &parse_meta(&source),
            &source,
            &BTreeSet::new(),
            LIMITS,
            None,
        )
    }

    #[test]
    fn positive_tests_run_in_both_modes() {
        let results = run("/*---\n---*/", "check(typeof this === 'object' || true);");
        assert_eq!(results.len(), 2);
        assert_eq!(combine(&results), Status::Pass);
        // Strict mode changes `this` in a function.
        let results = run(
            "/*---\n---*/",
            "check((function () { return this === undefined; })());",
        );
        assert!(matches!(results[0], ("sloppy", Status::Fail(_))));
        assert_eq!(results[1], ("strict", Status::Pass));
        assert!(matches!(combine(&results), Status::Fail(_)));
    }

    #[test]
    fn negative_tests_check_phase_and_constructor() {
        let parse = "/*---\nnegative:\n  phase: parse\n  type: SyntaxError\n---*/";
        assert_eq!(combine(&run(parse, "var 1;")), Status::Pass);
        assert!(matches!(combine(&run(parse, "var x;")), Status::Fail(_)));
        // A runtime error is not a parse error.
        assert!(matches!(combine(&run(parse, "null.x;")), Status::Fail(_)));
        let runtime = "/*---\nnegative:\n  phase: runtime\n  type: TypeError\n---*/";
        assert_eq!(combine(&run(runtime, "null.x;")), Status::Pass);
        let wrong = "/*---\nnegative:\n  phase: runtime\n  type: RangeError\n---*/";
        assert!(matches!(combine(&run(wrong, "null.x;")), Status::Fail(_)));
        let custom = "/*---\nnegative:\n  phase: runtime\n  type: Test262Error\n---*/";
        assert_eq!(combine(&run(custom, "check(false);")), Status::Pass);
    }

    #[test]
    fn an_error_of_the_module_run_is_never_a_negative_pass() {
        let mut rt = swb_js::Runtime::new(swb_js::RuntimeConfig::default()).expect("a runtime");
        // The last thrown value is a TypeError, as if the run had thrown it.
        let _ = rt.eval("throw new TypeError('x')");
        let meta = parse_meta(
            "/*---\nflags: [module]\nnegative:\n  phase: runtime\n  type: TypeError\n---*/",
        );
        let other = ScriptError::Uncaught {
            name: "TypeError".into(),
            message: "x".into(),
            offset: None,
        };
        assert!(matches!(
            judge_module(&rt, &meta, Err(ModuleFailure::Other(other))),
            Status::Fail(_)
        ));
    }

    #[test]
    fn a_pending_module_evaluation_is_a_failure_unless_the_test_is_async() {
        let rt = swb_js::Runtime::new(swb_js::RuntimeConfig::default()).expect("a runtime");
        let pending =
            |header: &str| judge_module(&rt, &parse_meta(header), Err(ModuleFailure::Pending));
        assert!(matches!(
            pending("/*---\nflags: [module]\n---*/"),
            Status::Fail(_)
        ));
        // A negative test did not complete with its error.
        assert!(matches!(
            pending(
                "/*---\nflags: [module]\nnegative:\n  phase: runtime\n  type: TypeError\n---*/"
            ),
            Status::Fail(_)
        ));
        // An async test is judged by `$DONE` afterwards.
        assert_eq!(
            pending("/*---\nflags: [module, async]\n---*/"),
            Status::Pass
        );
    }

    #[test]
    fn a_module_that_never_ends_fails_in_the_runner() {
        let source = "/*---\nflags: [module]\n---*/\n\
            await new Promise(function () {}); throw new Error('must not pass');";
        let results = run_test(
            "",
            &parse_meta(source),
            source,
            &BTreeSet::new(),
            LIMITS,
            None,
        );
        assert!(matches!(combine(&results), Status::Fail(_)));
    }

    #[test]
    fn unsupported_constructs_are_counted_apart() {
        // Since 3a-3 the shell compiles every construct; the engine's
        // thrown refusals (the Function constructor) still count apart.
        let results = run(
            "/*---\n---*/",
            "throw new SyntaxError('not supported yet (construct)');",
        );
        assert!(matches!(combine(&results), Status::Unsupported(_)));
    }

    #[test]
    fn skipped_tests_do_not_run() {
        let results = run("/*---\nflags: [CanBlockIsTrue]\n---*/", "throw 1;");
        assert_eq!(
            combine(&results),
            Status::Skipped("flag CanBlockIsTrue".into())
        );
    }

    const ASYNC_HARNESS: &str = "function Test262Error(m) { this.message = m; }\n\
        function $DONE(e) { print(e ? 'Test262:AsyncTestFailure:' + e : 'Test262:AsyncTestComplete'); }";

    fn run_async(body: &str) -> Status {
        let source = format!("/*---\nflags: [async]\n---*/\n{body}");
        combine(&run_test(
            ASYNC_HARNESS,
            &parse_meta(&source),
            &source,
            &BTreeSet::new(),
            LIMITS,
            None,
        ))
    }

    #[test]
    fn async_tests_pass_only_when_done_reports_completion() {
        assert_eq!(
            run_async("Promise.resolve().then(() => $DONE());"),
            Status::Pass
        );
        assert!(matches!(
            run_async("Promise.resolve().then(() => $DONE('boom'));"),
            Status::Fail(message) if message.contains("AsyncTestFailure")
        ));
        // Neither line: the jobs never called `$DONE`.
        assert!(matches!(
            run_async("new Promise(() => {}).then(() => $DONE());"),
            Status::Fail(_)
        ));
        // A synchronous error fails as before.
        assert!(matches!(run_async("throw 1;"), Status::Fail(_)));
        // A rejection without a handler does not fail a test.
        assert_eq!(run_async("Promise.reject(1); $DONE();"), Status::Pass);
    }

    #[test]
    fn thrown_primitives_are_not_unnamed() {
        let rt = swb_js::Runtime::new(swb_js::RuntimeConfig::default()).expect("runtime");
        let error = ScriptError::Uncaught {
            name: String::new(),
            message: "Test262: x".into(),
            offset: None,
        };
        assert_eq!(failure_text(&rt, &error), "Uncaught Test262: x");
    }

    #[test]
    fn normalise_removes_operands() {
        assert_eq!(normalise("Expected «a b» and «c»"), "Expected «…» and «…»");
    }
}
