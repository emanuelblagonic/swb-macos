//! The collector, the budgets and the limits of the API. The behaviour that
//! pages see is compared with Chrome in `tests/web_assembly.rs`.

use std::time::Duration;

use swb_js::{Runtime, Value};

use super::agent::agent;
use crate::state::state;
use crate::{ClockMode, Evaluation, JsonForm, PageClock, ScriptRuntime};

/// A writer of modules: `M(type section, ...)` from lists of bytes.
const LIB: &str = "
const W = WebAssembly;
const u = n => { const o = []; do { let b = n & 127; n >>>= 7; if (n) b |= 128; o.push(b); } while (n); return o; };
const vec = a => [...u(a.length), ...a.flat(9)];
const M = sections => {
  const b = [0, 97, 115, 109, 1, 0, 0, 0];
  for (const [id, items] of sections) { const c = vec(items); b.push(id, ...u(c.length), ...c); }
  return new Uint8Array(b);
};
const code = body => [...u(body.length + 2), 0, ...body, 11];
const name = (text, kind, index) => [text.length, ...[...text].map(c => c.charCodeAt()), kind, index];
const refuse = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
";

fn runtime() -> ScriptRuntime {
    let mut runtime =
        ScriptRuntime::new(PageClock::new(ClockMode::Virtual, None)).expect("a runtime");
    run(&mut runtime, LIB);
    runtime
}

fn run(runtime: &mut ScriptRuntime, source: &str) -> Value {
    runtime.rt.eval(source).expect("the script runs")
}

fn text(runtime: &mut ScriptRuntime, source: &str) -> String {
    let value = run(runtime, source);
    runtime.rt.display(value).trim_matches('"').to_owned()
}

/// The instances, memories and values that the store has after a collection.
fn counts(rt: &mut Runtime) -> [usize; 3] {
    rt.collect();
    let store = &agent(rt).expect("the store").store;
    store.borrow().counts()
}

#[test]
fn the_collector_frees_cycles_of_both_sides() {
    let mut runtime = runtime();
    // An instance with a memory and a table of `externref`; the import and
    // the element refer to the exports, so each cycle crosses the border.
    run(
        &mut runtime,
        "const module = new W.Module(M([
           [1, [[96, 0, 0]]], [2, [[1, 109, 1, 102, 0, 0]]], [3, [0]], [4, [[111, 0, 2]]],
           [5, [[0, 1]]], [7, [name('t', 1, 0), name('m', 2, 0), name('f', 0, 0), name('g', 0, 1)]],
           [10, [code([])]]]));
         const make = () => {
           const hold = {};
           hold.x = new W.Instance(module, { m: { f() { return hold } } }).exports;
           hold.x.t.set(0, hold);
           hold.b = hold.x.m.buffer;
           return hold;
         };
         let kept = make();
         for (let i = 0; i < 100; i++) make();
         0;",
    );
    // The import and the element; the second element is `undefined`.
    let rt = &mut runtime.rt;
    let [instances, memories, values] = counts(rt);
    assert_eq!([instances, memories], [1, 1]);
    assert!(values <= 4, "{values} values");
    // One object keeps the whole graph: a function, a buffer, a table.
    for part in [
        "kept.x.f",
        "kept.x.g",
        "kept.b",
        "kept.x.t",
        "kept.x.m",
        "kept.x.t.get(0)",
    ] {
        run(
            &mut runtime,
            &format!("kept = {{ part: {part}, x: make().x }}; 0;"),
        );
        let [instances, memories, _] = counts(&mut runtime.rt);
        let expected = if part == "kept.b" || part == "kept.x.m" {
            // A memory does not refer to its instance.
            [1, 2]
        } else {
            [2, 2]
        };
        assert_eq!([instances, memories], expected, "{part}");
        assert_eq!(text(&mut runtime, "kept.x.t.get(0).x === kept.x"), "true");
        run(&mut runtime, "kept = make(); 0;");
    }
    run(&mut runtime, "kept = null;");
    assert_eq!(counts(&mut runtime.rt), [0, 0, 0]);
}

#[test]
fn values_live_as_long_as_what_holds_them() {
    let mut runtime = runtime();
    run(
        &mut runtime,
        "const g = new W.Global({ value: 'externref', mutable: true }, { a: 1 });
         const t = new W.Table({ element: 'externref', initial: 3 }, { b: 2 });
         const tag = new W.Tag({ parameters: ['externref'] });
         const e = new W.Exception(tag, [{ c: 3 }]);",
    );
    runtime.rt.collect();
    run(
        &mut runtime,
        "for (let i = 0; i < 1000; i++) new W.Global({ value: 'externref' }, {});",
    );
    let values = "[g.value.a, t.get(2).b, e.getArg(tag, 0).c].join()";
    assert_eq!(text(&mut runtime, values), "1,2,3");
    assert_eq!(counts(&mut runtime.rt)[2], 3);
    run(
        &mut runtime,
        "g.value = null; t.set(0, 1); t.set(1, 2); t.set(2, 3);",
    );
    assert_eq!(counts(&mut runtime.rt)[2], 4);
}

#[test]
fn memories_have_a_budget_and_dead_ones_give_back() {
    let mut runtime = runtime();
    assert_eq!(
        text(
            &mut runtime,
            "for (let i = 0; i < 200; i++) new W.Memory({ initial: 4000 }).buffer.byteLength"
        ),
        "262144000"
    );
    // Memories that live reach the limit of the page.
    assert_eq!(
        text(
            &mut runtime,
            "const list = []; refuse(() => { for (;;) list.push(new W.Memory({ initial: 4000 })) })"
        ),
        "RangeError: WebAssembly.Memory(): could not allocate memory"
    );
    assert_eq!(text(&mut runtime, "list.length"), "8");
    assert_eq!(
        text(&mut runtime, "refuse(() => list[0].grow(10000))"),
        "RangeError: WebAssembly.Memory.grow(): Maximum memory size exceeded"
    );
    assert_eq!(
        text(
            &mut runtime,
            "refuse(() => new W.Memory({ initial: 20000 }))"
        ),
        "RangeError: WebAssembly.Memory(): could not allocate memory"
    );
    run(&mut runtime, "list.length = 0;");
    assert_eq!(
        text(&mut runtime, "new W.Memory({ initial: 16384 }).grow(0)"),
        "16384"
    );
}

#[test]
fn large_tables() {
    let mut runtime = runtime();
    let source = "const t = new W.Table({ element: 'externref', initial: 1e7 }, 'x');
                  t.get(9999999) + refuse(() => t.grow(1))";
    assert_eq!(
        text(&mut runtime, source),
        "xRangeError: WebAssembly.Table.grow(): failed to grow table by 1"
    );
}

/// The text of an evaluation that fails.
fn failure(runtime: &mut ScriptRuntime, source: &str) -> String {
    match runtime.evaluate(source, JsonForm::Strict) {
        Evaluation::Value(value) => panic!("{source}: {value}"),
        Evaluation::Error(text) => text,
    }
}

/// An instance that calls its import in an endless loop (`f`), loops without
/// a call (`g`), and calls its import once (`h`).
const LOOPS: &str = "const loops = js => new W.Instance(new W.Module(M([
    [1, [[96, 0, 0]]], [2, [[1, 109, 1, 102, 0, 0]]], [3, [0, 0, 0]],
    [7, [name('f', 0, 1), name('g', 0, 2), name('h', 0, 3)]],
    [10, [code([3, 64, 16, 0, 12, 0, 11]), code([3, 64, 12, 0, 11]), code([16, 0])]]])),
    { m: { f: js } }).exports;
    const fills = n => new W.Instance(new W.Module(M([
      [1, [[96, 0, 0]]], [3, [0]], [5, [[0, ...u(5000)]]], [7, [name('f', 0, 0)]],
      [10, [code(Array(n).fill([65, 0, 65, 1, 65, 128, 128, 128, 156, 1, 252, 11, 0]).flat())]]])))
      .exports.f();";

/// Exceptions of a thousand vectors, which are dead at once, do not fill the
/// memory: thrown in a loop of the code, by calls of a script, and made by a
/// script.
#[test]
fn dead_exceptions_give_their_memory_back() {
    let mut runtime = runtime();
    run(
        &mut runtime,
        "const zeros = Array(1000).fill([253, 12, ...Array(16).fill(0)]).flat();
         const x = new W.Instance(new W.Module(M([
           [1, [[96, 0, 0], [96, vec(Array(1000).fill([123])), 0], [96, 1, 127, 0]]],
           [3, [0, 2]], [13, [[0, 1]]], [7, [name('t', 0, 0), name('l', 0, 1)]],
           [10, [code([...zeros, 8, 0]),
             code([3, 64, 6, 64, 16, 0, 25, 11, 32, 0, 65, 1, 107, 34, 0, 13, 0, 11])]]]))).exports;
         const tag = new W.Tag({ parameters: Array(1000).fill('f64') });
         const list = Array(1000).fill(1);
         0;",
    );
    for source in [
        "x.l(100000)",
        "for (let i = 0; i < 20000; i++) try { x.t() } catch {}",
        "for (let i = 0; i < 20000; i++) new W.Exception(tag, list)",
    ] {
        run(&mut runtime, &format!("{{ {source} }} 0;"));
        // 160 MB to 1.6 GB of values.
        let used = state(&runtime.rt).expect("the state").wasm.budget.0.used();
        assert!(used < 64 << 20, "{source}: {used}");
    }
}

#[test]
fn the_time_limit_ends_endless_code() {
    for source in [
        "loops(() => {}).f()",
        "loops(() => {}).g()",
        // A script cannot catch the end.
        "loops(() => { for (;;) {} }).h()",
        "const x = loops(() => { try { x.g() } catch {} finally {} }); x.f()",
        "WebAssembly.Module.exports(new W.Module(M([]))).concat(loops(() => {}).g())",
        // 160 GB in code without a loop.
        "fills(500)",
    ] {
        let mut runtime = runtime();
        run(&mut runtime, LOOPS);
        runtime.set_time_limit(Duration::from_millis(100));
        let started = std::time::Instant::now();
        let text = failure(&mut runtime, &format!("(() => {{ {source} }})()"));
        assert!(!text.contains("Error:"), "{source}: {text}");
        assert!(started.elapsed() < Duration::from_secs(20), "{source}");
        // The store is as before.
        let agent = agent(&mut runtime.rt).expect("the store");
        assert_eq!(agent.store.borrow_mut().hold(0), 0, "{source}");
    }
}

#[test]
fn recursion_through_both_sides_ends_with_a_range_error() {
    // The stack of the thread that runs the scripts of a page.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let mut runtime = runtime();
            run(&mut runtime, LOOPS);
            let source = "let depth = 0;
                const x = loops(() => { depth++; x.h() });
                const first = refuse(() => x.h());
                const sort = loops(() => { [2, 1].sort(() => sort.h()) });
                first + ' ' + (depth > 100) + ' ' + refuse(() => sort.h()) + ' ' + refuse(() => x.h())";
            let error = "RangeError: Maximum call stack size exceeded";
            assert_eq!(
                text(&mut runtime, source),
                format!("{error} true {error} {error}")
            );
        })
        .expect("a thread")
        .join()
        .expect("no overflow of the stack");
}

#[test]
fn a_script_that_ran_nothing_has_no_store() {
    let mut runtime = ScriptRuntime::new(PageClock::real()).expect("a runtime");
    run(&mut runtime, "typeof WebAssemblyy + 'WebAssembly' in self");
    assert!(state(&runtime.rt).expect("the state").wasm.agent.is_none());
}
