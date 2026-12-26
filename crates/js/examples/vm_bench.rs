//! Measurements of the compiler and the interpreter for ADR 0026 ("Consequences") and
//! `docs/js-spike-report.md`: the instruction size, the code size of a
//! generated program, and the time of small programs (compare with
//! `node --jitless`, V8's interpreter, on the same programs; the
//! `--print-js` option writes them as a Node.js script). `--only TEXT`
//! runs only the programs whose name contains TEXT, without the code size
//! and time limit measurements (for A/B runs of a few programs).
//! `--host-global` (with `--only`) runs them with a global object as the
//! browser makes it (ADR 0028 section 4): a host object of class `Window`
//! with 300 more own properties and a prototype chain with an exotic
//! named properties object, behind a `WindowProxy` (ADR 0031 section 5).
//!
//! `cargo run --release -p swb-js --example vm_bench [-- --print-js | --only TEXT [--host-global]]`

use std::time::{Duration, Instant};

use swb_js::{
    Attributes, ClassSpec, Gc, HostData, HostHooks, Object, Property, PropertyKey, Runtime,
    RuntimeConfig, Value, VmResult,
};

/// The allocator of the shipped binaries (ADR 0029), so that the times are those of the browser.
#[cfg(not(target_env = "msvc"))]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// The benchmark programs: (name, source). Each source defines `run()`;
/// locals keep the loops out of the global object.
const PROGRAMS: &[(&str, &str)] = &[
    (
        "fib(27)",
        "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
         function run() { return fib(27); }",
    ),
    (
        "sum 10M integers",
        "function run() { var s = 0; for (var i = 0; i < 10000000; i++) { s += i; } return s; }",
    ),
    (
        "o.x = o.x + o.y, 5M times",
        "function run() { var o = {x: 0, y: 1}; for (var i = 0; i < 5000000; i++) { o.x = o.x + o.y; } return o.x; }",
    ),
    (
        "closure counter 1M calls",
        "function make() { var n = 0; return function () { n++; return n; }; }
         function run() { var c = make(); var r = 0; for (var i = 0; i < 1000000; i++) { r = c(); } return r; }",
    ),
    (
        "1M small objects",
        "function run() { var last; for (var i = 0; i < 1000000; i++) { last = {a: i, b: i + 0.5, c: 'x'}; } return last.a; }",
    ),
    (
        "string: 20k appends of 'ab'",
        "function run() { var s = ''; for (var i = 0; i < 20000; i++) { s += 'ab'; } return s.length; }",
    ),
    (
        "sum 10M integers in a try",
        "function run() { var s = 0; for (var i = 0; i < 10000000; i++) { try { s += i; } catch (e) { s = 0; } } return s; }",
    ),
    (
        "sum 10M integers in a try-finally",
        "function run() { var s = 0; for (var i = 0; i < 10000000; i++) { try { s += i; } finally { s += 0; } } return s; }",
    ),
    (
        "throw and catch 1M times",
        "function run() { var c = 0; for (var i = 0; i < 1000000; i++) { try { throw i; } catch (e) { c += e; } } return c; }",
    ),
    (
        "throw TypeError 1M times",
        "function run() { var c = 0; for (var i = 0; i < 1000000; i++) { try { null.x; } catch (e) { c++; } } return c; }",
    ),
    (
        "throw new Error 1M times",
        "function run() { var c = 0; for (var i = 0; i < 1000000; i++) { try { throw new Error('x'); } catch (e) { c++; } } return c; }",
    ),
    (
        "throw new Error 10 frames deep, 200k times",
        "function d(n) { if (n) return d(n - 1); throw new Error('x'); }
         function run() { var c = 0; for (var i = 0; i < 200000; i++) { try { d(10); } catch (e) { c++; } } return c; }",
    ),
    (
        "new Error and read stack, 100k times",
        "function d(n) { return n ? d(n - 1) : new Error('x'); }
         function run() { var c = 0; for (var i = 0; i < 100000; i++) { c += d(5).stack.length; } return c; }",
    ),
    (
        "forEach over 1M elements",
        "var arr = []; for (var i = 0; i < 1000000; i++) arr[i] = i;
         function run() { var s = 0; arr.forEach(function (x) { s += x; }); return s; }",
    ),
    (
        "for loop over 1M elements",
        "var arr = []; for (var i = 0; i < 1000000; i++) arr[i] = i;
         function run() { var s = 0; for (var i = 0; i < arr.length; i++) { s += arr[i]; } return s; }",
    ),
    (
        "array: a[i] = a[i] + 1 over 1M elements, 5 passes",
        "var arr = []; for (var i = 0; i < 1000000; i++) arr[i] = i;
         function run() { for (var k = 0; k < 5; k++) { for (var i = 0; i < arr.length; i++) { arr[i] = arr[i] + 1; } } return arr[10]; }",
    ),
    (
        "Float64Array: a[i] = a[i] * 1.5 over 1M elements, 5 passes",
        "var arr = new Float64Array(1000000); for (var i = 0; i < arr.length; i++) arr[i] = i;
         function run() { for (var k = 0; k < 5; k++) { for (var i = 0; i < arr.length; i++) { arr[i] = arr[i] * 1.5; } } return arr[10]; }",
    ),
    (
        "Uint8Array: a[i] = a[i] + 1 over 1M elements, 5 passes",
        "var arr = new Uint8Array(1000000);
         function run() { for (var k = 0; k < 5; k++) { for (var i = 0; i < arr.length; i++) { arr[i] = arr[i] + 1; } } return arr[10]; }",
    ),
    (
        "4 x 4 matrix products in Float32Arrays, 100k times",
        "var a = new Float32Array(16), b = new Float32Array(16), o = new Float32Array(16); for (var i = 0; i < 16; i++) { a[i] = i * 0.25 + 1; b[i] = 17 - i; }
         function mul(o, a, b) { for (var i = 0; i < 4; i++) { for (var j = 0; j < 4; j++) { var s = 0; for (var k = 0; k < 4; k++) { s += a[i * 4 + k] * b[k * 4 + j]; } o[i * 4 + j] = s; } } }
         function run() { for (var n = 0; n < 100000; n++) { mul(o, a, b); } return o[5]; }",
    ),
    (
        "4 x 4 matrix products in an array, a[0] = v, 100k times",
        "var m = []; for (var i = 0; i < 48; i++) m.push(i * 0.25 + 1);
         function run() { var o = m.slice(32); for (var n = 0; n < 100000; n++) { o[0] = m[0] * m[16] + m[1] * m[20] + m[2] * m[24] + m[3] * m[28]; o[1] = m[0] * m[17] + m[1] * m[21]; o[2] = o[0] + o[1]; o[3] = o[2]; } return o[3]; }",
    ),
    (
        "join 1M elements",
        "var arr = []; for (var i = 0; i < 1000000; i++) arr[i] = i;
         function run() { return arr.join().length; }",
    ),
    (
        "1M calls that read arguments",
        "function f(a, b) { return arguments.length + arguments[0] + b; }
         function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += f(i, 1); } return s; }",
    ),
    (
        "1M calls that write mapped arguments",
        "function f(a, b) { arguments[1] = a; return b + a; }
         function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += f(i, 1); } return s; }",
    ),
    (
        "1M calls of new Function code",
        "var add = new Function('a', 'b', 'return a + b');
         function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s = add(s, 1); } return s; }",
    ),
    (
        "global: 3 reads of globals per step, 5M steps",
        "var step = 1;
         function run() { var s = 0; for (var i = 0; i < 5000000; i++) { s += step; if (Math === undefined) s = 0; } return s; }",
    ),
    (
        "window: read of window.x, 5M times",
        "globalThis.winx = 1; var win = globalThis;
         function run() { var w = win; var s = 0; for (var i = 0; i < 5000000; i++) { s += w.winx; } return s; }",
    ),
    (
        "window: write of window.x, 5M times",
        "globalThis.winx = 1; var win = globalThis;
         function run() { var w = win; for (var i = 0; i < 5000000; i++) { w.winx = i; } return w.winx; }",
    ),
    (
        "window: call of window.f(), 3M times",
        "globalThis.winf = function (a) { return a + 1; }; var win = globalThis;
         function run() { var w = win; var s = 0; for (var i = 0; i < 3000000; i++) { s = w.winf(s); } return s; }",
    ),
    (
        "window: this of a sloppy function, 3M calls",
        "function me() { return this; }
         function run() { var o; for (var i = 0; i < 3000000; i++) { o = me(); } return o === globalThis; }",
    ),
    (
        "string: indexOf 1M calls",
        "function run() { var h = 'the quick brown fox jumps over the lazy dog, again and again'; var r = 0; for (var i = 0; i < 1000000; i++) { r += h.indexOf('lazy') + h.indexOf('x', 30); } return r; }",
    ),
    (
        "string: slice and charCodeAt 1M calls",
        "function run() { var h = 'the quick brown fox jumps over the lazy dog'; var r = 0; for (var i = 0; i < 1000000; i++) { r += h.slice(4, 9).length + h.charCodeAt(i % 40); } return r; }",
    ),
    (
        "string: split 100k times into 8 pieces",
        "function run() { var h = 'a,bb,ccc,dddd,eeeee,ffffff,ggggggg,h'; var r = 0; for (var i = 0; i < 100000; i++) { r += h.split(',').length; } return r; }",
    ),
    (
        "array: sort 100k integers (default order)",
        "var data = (function () { var d = [], x = 1; for (var i = 0; i < 100000; i++) { x = (x * 1103515245 + 12345) % 2147483648; d.push(x | 0); } return d; })();
         function run() { var s = data.slice().sort(); return s[0] + s[99999]; }",
    ),
    (
        "array: sort 100k integers with (a, b) => a - b",
        "var data = (function () { var d = [], x = 1; for (var i = 0; i < 100000; i++) { x = (x * 1103515245 + 12345) % 2147483648; d.push(x | 0); } return d; })();
         function run() { var s = data.slice().sort(function (a, b) { return a - b; }); return s[0] + s[99999]; }",
    ),
    (
        "map: set and get of 100k integer keys",
        "function run() { var m = new Map(); for (var i = 0; i < 100000; i++) m.set(i, i); var s = 0; for (var i = 0; i < 100000; i++) s += m.get(i); return s + m.size; }",
    ),
    (
        "map: set and get of 100k string keys",
        "var keys = []; for (var i = 0; i < 100000; i++) keys.push('key' + i);
         function run() { var m = new Map(); for (var i = 0; i < 100000; i++) m.set(keys[i], i); var s = 0; for (var i = 0; i < 100000; i++) s += m.get(keys[i]); return s + m.size; }",
    ),
    (
        "set: add and has of 100k integers",
        "function run() { var m = new Set(); for (var i = 0; i < 100000; i++) m.add(i); var s = 0; for (var i = 0; i < 100000; i++) if (m.has(i)) s++; return s + m.size; }",
    ),
    (
        "map: for-of over 100k entries, 5 times",
        "var m = new Map(); for (var i = 0; i < 100000; i++) m.set(i, i);
         function run() { var s = 0; for (var r = 0; r < 5; r++) for (var [k, v] of m) s += k + v; return s; }",
    ),
    (
        "set: for-of over 100k values, 5 times",
        "var m = new Set(); for (var i = 0; i < 100000; i++) m.add(i);
         function run() { var s = 0; for (var r = 0; r < 5; r++) for (var v of m) s += v; return s; }",
    ),
    (
        "weakmap: set and get of 100k object keys",
        "var keys = []; for (var i = 0; i < 100000; i++) keys.push({ i: i });
         function run() { var m = new WeakMap(); for (var i = 0; i < 100000; i++) m.set(keys[i], i); var s = 0; for (var i = 0; i < 100000; i++) s += m.get(keys[i]); return s; }",
    ),
    (
        "map: 1M alternating inserts and deletes",
        "function run() { var m = new Map(); for (var i = 0; i < 1000000; i++) { m.set(i, i); if (i > 10) m.delete(i - 10); } return m.size; }",
    ),
    (
        "iterator: values().map().filter().toArray() of 100k, 5 times",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         function run() { var n = 0; for (var r = 0; r < 5; r++) n += data.values().map(function (x) { return x + 1; }).filter(function (x) { return x % 2 === 0; }).toArray().length; return n; }",
    ),
    (
        "iterator: Iterator.from(user iterator).map().toArray() of 100k, 5 times",
        "function run() { var n = 0; for (var r = 0; r < 5; r++) { var i = 0; var it = { next: function () { return i < 100000 ? { value: i++, done: false } : { value: undefined, done: true }; } }; n += Iterator.from(it).map(function (x) { return x + 1; }).toArray().length; } return n; }",
    ),
    (
        "iterator: take, drop, flatMap and reduce over 100k, 5 times",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         function run() { var n = 0; for (var r = 0; r < 5; r++) n += data.values().drop(10).take(90000).flatMap(function (x) { return [x, x]; }).reduce(function (a, b) { return a + b; }, 0) % 1000; return n; }",
    ),
    (
        "iterator: for-of over map().filter() of 100k, 5 times",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         function run() { var s = 0; for (var r = 0; r < 5; r++) for (var v of data.values().map(function (x) { return x + 1; }).filter(function (x) { return x % 2 === 0; })) s += v; return s; }",
    ),
    (
        "generator: for-of over 1M yielded values",
        "function* count(n) { for (var i = 0; i < n; i++) yield i; }
         function run() { var s = 0; for (var v of count(1000000)) s += v; return s; }",
    ),
    (
        "generator: yield* chain of depth 10, 100k values",
        "function* leaf(n) { for (var i = 0; i < n; i++) yield i; }
         function* level(k, n) { if (k === 0) yield* leaf(n); else yield* level(k - 1, n); }
         function run() { var s = 0; for (var v of level(10, 100000)) s += v; return s; }",
    ),
    (
        "array: 1M push, then 1M pop",
        "function run() { var a = []; for (var i = 0; i < 1000000; i++) a.push(i); var s = 0; while (a.length) s += a.pop(); return s; }",
    ),
    (
        "array: indexOf on 100k elements, 200 times",
        "var arr = []; for (var i = 0; i < 100000; i++) arr.push(i);
         function run() { var r = 0; for (var i = 0; i < 200; i++) r += arr.indexOf(99999 - (i % 10)); return r; }",
    ),
    (
        "array: filter of 100k elements, 10 times",
        "var arr = []; for (var i = 0; i < 100000; i++) arr.push(i);
         function run() { var r = 0; for (var i = 0; i < 10; i++) r += arr.filter(function (x) { return x & 1; }).length; return r; }",
    ),
    (
        "array: reduce of 100k elements, 10 times",
        "var arr = []; for (var i = 0; i < 100000; i++) arr.push(i);
         function run() { var r = 0; for (var i = 0; i < 10; i++) r += arr.reduce(function (a, b) { return a + b; }, 0); return r; }",
    ),
    (
        "JSON.parse of a 1 MB text",
        r#"var text = (function () { var items = []; for (var i = 0; i < 5000; i++) items.push({ id: i, name: 'item ' + i, tags: ['alpha', 'beta', 'gamma'], price: i * 1.25 + 0.01, active: i % 2 === 0, note: null, nested: { x: i, y: [i, i + 1, i + 2], s: 'text with "escapes" and \n a break and \u00e9' } }); return JSON.stringify(items, null, 1); })();
         function run() { return JSON.parse(text).length + text.length; }"#,
    ),
    (
        "JSON.stringify of the 1 MB result",
        r#"var value = (function () { var items = []; for (var i = 0; i < 5000; i++) items.push({ id: i, name: 'item ' + i, tags: ['alpha', 'beta', 'gamma'], price: i * 1.25 + 0.01, active: i % 2 === 0, note: null, nested: { x: i, y: [i, i + 1, i + 2], s: 'text with "escapes" and \n a break and \u00e9' } }); return JSON.parse(JSON.stringify(items, null, 1)); })();
         function run() { return JSON.stringify(value, null, 1).length; }"#,
    ),
    (
        "JSON.stringify of the result without indentation",
        r#"var value = (function () { var items = []; for (var i = 0; i < 5000; i++) items.push({ id: i, name: 'item ' + i, tags: ['alpha', 'beta', 'gamma'], price: i * 1.25 + 0.01, active: i % 2 === 0, note: null, nested: { x: i, y: [i, i + 1, i + 2], s: 'text with "escapes" and \n a break and \u00e9' } }); return items; })();
         function run() { return JSON.stringify(value).length; }"#,
    ),
    (
        "string: replace, trim, padStart 300k calls",
        "function run() { var r = 0; for (var i = 0; i < 300000; i++) { r += ' x-y-z '.trim().replace('-', '+').padStart(8, '.').length; } return r; }",
    ),
    (
        "string: toLowerCase, toUpperCase 4M calls on 10 units",
        "function run() { var a = 'Hello, Wor', b = 'hello, wor'; var r = 0; for (var i = 0; i < 1000000; i++) { r += a.toLowerCase().length + b.toLowerCase().length + a.toUpperCase().length + b.toUpperCase().length; } return r; }",
    ),
    (
        "string: normalize('NFC') 2M calls on normalized text",
        "function run() { var s = 'caf' + String.fromCharCode(233) + ' cr' + String.fromCharCode(232) + 'me'; var w = 'a' + String.fromCharCode(0x3b1, 0x3b2, 0x3b3, 0x44f); var r = 0; for (var i = 0; i < 1000000; i++) { r += s.normalize('NFC').length + w.normalize().length; } return r; }",
    ),
    (
        "string: localeCompare 1M calls",
        "function run() { var a = 'apple pie', b = 'Apple tart'; var r = 0; for (var i = 0; i < 1000000; i++) { r += a.localeCompare(b); } return r; }",
    ),
    // The promise programs return a promise; the time includes the jobs
    // (`Runtime::run_jobs`; in Node.js, `await run()`).
    (
        "promise: chain of 100k then",
        "function inc(v) { return v + 1; }
         function run() { var p = Promise.resolve(0); for (var i = 0; i < 100000; i++) p = p.then(inc); return p; }",
    ),
    (
        "promise: Promise.all of 100k values",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         function run() { return Promise.all(data).then(function (v) { return v.length; }); }",
    ),
    (
        "promise: 100k Promise.resolve(i).then",
        "function run() { var n = 0; for (var i = 0; i < 100000; i++) Promise.resolve(i).then(function (v) { n += v; }); return Promise.resolve().then(function () { return n; }); }",
    ),
    (
        "async: 100k await in a loop",
        "async function loop() { var s = 0; for (var i = 0; i < 100000; i++) s += await i; return s; }
         function run() { return loop(); }",
    ),
    (
        "async: 100k calls of an async function",
        "async function f(x) { return x + 1; }
         function run() { var p; for (var i = 0; i < 100000; i++) p = f(i); return p; }",
    ),
    (
        "async: recursion of depth 1000, 100 times",
        "async function d(n) { if (n) await d(n - 1); return n; }
         async function all() { var t = 0; for (var k = 0; k < 100; k++) t += await d(1000); return t; }
         function run() { return all(); }",
    ),
    (
        "async: for await over an async generator of 100k values",
        "async function* values(n) { for (var i = 0; i < n; i++) yield i; }
         async function sum() { var s = 0; for await (var v of values(100000)) s += v; return s; }
         function run() { return sum(); }",
    ),
    (
        "async: for await over an array of 100k values",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         async function sum() { var s = 0; for await (var v of data) s += v; return s; }
         function run() { return sum(); }",
    ),
    (
        "async: Array.fromAsync of 100k values",
        "var data = []; for (var i = 0; i < 100000; i++) data.push(i);
         function run() { return Array.fromAsync(data).then(function (a) { return a.length; }); }",
    ),
    (
        "regexp: test 300k times",
        "function run() { var r = /a+b/; var n = 0; for (var i = 0; i < 300000; i++) if (r.test('xxaab')) n++; return n; }",
    ),
    (
        "regexp: exec with groups 300k times",
        "function run() { var r = /(\\w+)@(\\w+)\\.com/; var n = 0; for (var i = 0; i < 300000; i++) n += r.exec('mail: joe@example.com')[1].length; return n; }",
    ),
    (
        "regexp: 300k evaluations of a literal",
        "function run() { var n = 0; for (var i = 0; i < 300000; i++) n += /a/g.lastIndex; return n; }",
    ),
    (
        "regexp: 300k replace of a short string",
        "function run() { var n = 0; for (var i = 0; i < 300000; i++) n += 'hello world'.replace(/o/g, '0').length; return n; }",
    ),
    (
        "regexp: global replace, 1M matches in 3M units",
        "var s = 'ab,'.repeat(1000000);
         function run() { return s.replace(/,/g, ';').length; }",
    ),
    (
        "regexp: global replace with $1, 1M matches",
        "var s = 'ab,'.repeat(1000000);
         function run() { return s.replace(/(b),/g, '$1;').length; }",
    ),
    (
        "regexp: global replace with a function, 1M matches",
        "var s = 'ab,'.repeat(1000000);
         function run() { return s.replace(/,/g, function () { return ';'; }).length; }",
    ),
    (
        "regexp: split 3M units into 1M pieces",
        "var s = 'ab,'.repeat(1000000);
         function run() { return s.split(/,/).length; }",
    ),
    (
        "regexp: match with g, 1M matches",
        "var s = 'ab,'.repeat(1000000);
         function run() { return s.match(/b/g).length; }",
    ),
    (
        "regexp: matchAll, 300k matches",
        "var s = 'ab,'.repeat(300000);
         function run() { var n = 0; for (var m of s.matchAll(/b/g)) n++; return n; }",
    ),
    (
        "proxy: 1M reads without a trap",
        "function run() { var p = new Proxy({ x: 1 }, {}); var s = 0; for (var i = 0; i < 1000000; i++) s += p.x; return s; }",
    ),
    (
        "proxy: 1M reads with a get trap",
        "function run() { var p = new Proxy({ x: 1 }, { get: function (t, k) { return t[k]; } }); var s = 0; for (var i = 0; i < 1000000; i++) s += p.x; return s; }",
    ),
    (
        "proxy: 1M writes with a set trap",
        "function run() { var p = new Proxy({ x: 1 }, { set: function (t, k, v) { t[k] = v; return true; } }); for (var i = 0; i < 1000000; i++) p.x = i; return p.x; }",
    ),
    (
        "proxy: 100k Object.keys with an ownKeys trap",
        "function run() { var p = new Proxy({ a: 1, b: 2, c: 3 }, { ownKeys: function (t) { return Reflect.ownKeys(t); } }); var n = 0; for (var i = 0; i < 100000; i++) n += Object.keys(p).length; return n; }",
    ),
    (
        "proxy: 1M calls with an apply trap",
        "function run() { var p = new Proxy(function (a) { return a; }, { apply: function (t, s, a) { return a[0]; } }); var n = 0; for (var i = 0; i < 1000000; i++) n += p(1); return n; }",
    ),
    (
        "bigint: 1M multiply-add-modulo steps on 64-bit values",
        "function run() { var s = 1n, m = 18446744073709551557n; for (var i = 0n; i < 1000000n; i++) { s = (s * 6364136223846793005n + i) % m; } return s; }",
    ),
    (
        "bigint: 100k int64 joins and splits (shifts, masks, asIntN, Number)",
        "function run() { var n = 0; for (var i = 0; i < 100000; i++) { var v = BigInt.asIntN(64, BigInt(i) << 32n | BigInt(i * 7 >>> 0)); n += Number(v & 4294967295n) + Number(v >> 32n); } return n; }",
    ),
    (
        "dataview: 1M getInt32 reads",
        "function run() { var d = new DataView(new ArrayBuffer(4096)); for (var i = 0; i < 4096; i += 4) d.setInt32(i, Math.imul(i, 2654435761)); var s = 0; for (var k = 0; k < 1000; k++) for (var i = 0; i < 4096; i += 4) s = (s + d.getInt32(i, true)) | 0; return s; }",
    ),
    (
        "dataview: 1M setUint32 writes",
        "function run() { var d = new DataView(new ArrayBuffer(4096)); for (var k = 0; k < 1000; k++) for (var i = 0; i < 4096; i += 4) d.setUint32(i, k + i, true); return d.getUint32(4092, true); }",
    ),
    (
        "arraybuffer: 100k new ArrayBuffer(256) and slice",
        "function run() { var n = 0; for (var i = 0; i < 100000; i++) { var b = new ArrayBuffer(256); n += b.slice(i & 127).byteLength; } return n; }",
    ),
    (
        "typed: sum a Float64Array of 1M elements",
        "var f = new Float64Array(1000000); for (var i = 0; i < f.length; i++) f[i] = i * 0.5;
         function run() { var s = 0; for (var i = 0; i < f.length; i++) { s += f[i]; } return s; }",
    ),
    (
        "typed: fill a Uint8Array of 1M elements",
        "var u = new Uint8Array(1000000);
         function run() { for (var i = 0; i < 1000000; i++) { u[i] = i; } return u[999999]; }",
    ),
    (
        "typed: Int32Array read-modify-write, 1M times",
        "var a = new Int32Array(1024);
         function run() { for (var i = 0; i < 1000000; i++) { a[i & 1023] = (a[i & 1023] + i) | 0; } return a[1023]; }",
    ),
    (
        "array: fill an array of 1M elements",
        "var w = []; for (var i = 0; i < 1000000; i++) w[i] = 0;
         function run() { for (var i = 0; i < 1000000; i++) { w[i] = i & 255; } return w[999999]; }",
    ),
    (
        "array: read-modify-write, 1M times",
        "var b = []; for (var i = 0; i < 1024; i++) b[i] = 0;
         function run() { for (var i = 0; i < 1000000; i++) { b[i & 1023] = (b[i & 1023] + i) | 0; } return b[1023]; }",
    ),
    (
        "typed: 100k new Uint8Array(64) and subarray",
        "function run() { var n = 0; for (var i = 0; i < 100000; i++) { var t = new Uint8Array(64); n += t.subarray(i & 31).length; } return n; }",
    ),
    (
        "typed: default sort of a Float64Array of 1M random values",
        "var rnd = new Float64Array(1000000); var seed = 12345;
         for (var i = 0; i < rnd.length; i++) { seed = (seed * 1103515245 + 12345) % 2147483648; rnd[i] = seed / 7; }
         function run() { var c = rnd.slice(); c.sort(); return c[0] + c[999999]; }",
    ),
    (
        "typed: indexOf over a 1M Int32Array, 20 searches",
        "var q = new Int32Array(1000000); for (var i = 0; i < q.length; i++) q[i] = i;
         function run() { var n = 0; for (var k = 0; k < 20; k++) n += q.indexOf(-1 - k); return n; }",
    ),
    (
        "typed: map with a callback over 1M elements",
        "var m = new Int32Array(1000000); for (var i = 0; i < m.length; i++) m[i] = i;
         function run() { var o = m.map(function (x) { return x + 1; }); return o[999999]; }",
    ),
    (
        "typed: toBase64 of 16 MiB",
        "var e = new Uint8Array(16 << 20); e.fill(171);
         function run() { return typeof e.toBase64 === 'function' ? e.toBase64().length : Buffer.from(e.buffer).toString('base64').length; }",
    ),
    // The `date:` rows run in the zone of the system (the shell option
    // `--time-zone` is not used here), as `node --jitless` does.
    (
        "date: new Date(t).getFullYear(), 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += new Date(1.7e12 + i * 3600000).getFullYear(); } return s; }",
    ),
    (
        "date: new Date(t).getUTCFullYear(), 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += new Date(1.7e12 + i * 3600000).getUTCFullYear(); } return s; }",
    ),
    (
        "date: new Date(y, m, d), 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += new Date(2000 + (i & 31), i % 12, 1 + (i & 15)).getTime() & 255; } return s; }",
    ),
    (
        "date: Date.now(), 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += Date.now() > 0 ? 1 : 0; } return s; }",
    ),
    (
        "date: toISOString, 1M times",
        "function run() { var s = 0; var d = new Date(1.7e12); for (var i = 0; i < 1000000; i++) { d.setTime(1.7e12 + i * 977); s += d.toISOString().length; } return s; }",
    ),
    (
        "date: toString, 1M times",
        "function run() { var s = 0; var d = new Date(1.7e12); for (var i = 0; i < 1000000; i++) { d.setTime(1.7e12 + i * 977777); s += d.toString().length & 1; } return s; }",
    ),
    (
        "date: Date.parse of an ISO string, 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += Date.parse('2024-03-15T12:34:56.789Z') & 255; } return s; }",
    ),
    (
        "date: Date.parse of a local time string, 1M times",
        "function run() { var s = 0; for (var i = 0; i < 1000000; i++) { s += Date.parse('2024-03-15T12:34:56.789') & 255; } return s; }",
    ),
    // Strings of one unit, hashes of string keys, toFixed, shift on dense
    // arrays, integer results of `|`.
    (
        "string: for-of over 1M code units",
        "var s = 'abcdefghij'.repeat(100000);
         function run() { var n = 0; for (const c of s) { n += c.length; } return n; }",
    ),
    (
        "string: charAt, s[i] and at over 1M units",
        "var s = 'abcdefghij'.repeat(100000);
         function run() { var n = 0; for (var i = 0; i < 1000000; i++) { n += s.charAt(i).length + s[i].length + s.at(i).length; } return n; }",
    ),
    (
        "string: split into 1M one-unit pieces",
        "var s = 'abcdefghij'.repeat(100000);
         function run() { return s.split('').length; }",
    ),
    (
        "map: 1M set and get on 1,000 string keys",
        "var keys = []; for (var i = 0; i < 1000; i++) keys.push('key' + i);
         function run() { var m = new Map(); var s = 0; for (var j = 0; j < 500; j++) { for (var i = 0; i < 1000; i++) { m.set(keys[i], j); s += m.get(keys[i]); } } return s + m.size; }",
    ),
    (
        "number: toFixed(2), 1M calls",
        "function run() { var n = 0; for (var i = 0; i < 1000000; i++) { n += (i * 1.37).toFixed(2).length; } return n; }",
    ),
    (
        "array: shift all of 100k elements",
        "function run() { var a = []; for (var i = 0; i < 100000; i++) a.push(i); var s = 0; while (a.length) s += a.shift(); return s; }",
    ),
    (
        "array: store 1M results of (x * 1103515245 + 12345) % 2147483648 | 0, then sum",
        "function run() { var a = []; var x = 1; for (var i = 0; i < 1000000; i++) { x = (x * 1103515245 + 12345) % 2147483648; a.push(x | 0); } var s = 0; for (var i = 0; i < 1000000; i++) { s += a[i] & 255; } return s; }",
    ),
    (
        "let/const: locals in a loop, 10M iterations",
        "function run() { const k = 3; let s = 0; for (let i = 0; i < 10000000; i++) { const t = i + k; let u = t & 255; s += u; } return s; }",
    ),
    (
        "let/const: three captured constants read in a closure loop, 5M iterations",
        "function run() { const a = 1, b = 2, c = 3; let n = 0; const f = () => { let t = 0; for (let i = 0; i < 5000000; i++) { t += a + b + c; } return t; }; return f(); }",
    ),
    (
        "let/const: a closure called 3M times that reads a constant",
        "function run() { const k = 3; const add = (x) => x + k; let s = 0; for (let i = 0; i < 3000000; i++) { s = add(s) & 1023; } return s; }",
    ),
    (
        "destructuring: for (const [k, v] of map), 300k entries",
        "function run() { var m = new Map(); for (var i = 0; i < 300000; i++) m.set(i, i + 1); var s = 0; for (const [k, v] of m) { s += k + v; } return s; }",
    ),
    (
        "destructuring: const [a, b] = pair, 1M times",
        "function run() { var p = [1, 2], s = 0; for (var i = 0; i < 1000000; i++) { const [a, b] = p; s += a + b; } return s; }",
    ),
    (
        "destructuring: function f([a, b]), 1M calls",
        "function f([a, b]) { return a + b; } function run() { var p = [1, 2], s = 0; for (var i = 0; i < 1000000; i++) { s += f(p); } return s; }",
    ),
    (
        // The shape of a locale matcher in ES5 code: short tags split on
        // '-', reads past the end of the pieces, filter and join, and
        // arrays joined with concat and slice.
        "array: 100k locale tag matches (split, filter, join, concat, slice)",
        "var tags = ['en', 'en-US', 'en-GB', 'de', 'de-AT', 'zh-Hant-TW', 'sr-Latn-RS', 'pt-BR', 'es-419', 'fr-CA'];
         function append(to, from) { return to.concat(Array.prototype.slice.call(from)); }
         function run() {
           var score = 0;
           for (var i = 0; i < 10000; i++) {
             for (var j = 0; j < tags.length; j++) {
               var want = tags[(i + j) % tags.length].split('-');
               var have = tags[j].split('-');
               var key = [want[0], want[1], want[2]].filter(Boolean).join('-');
               var list = append(append([], want), have);
               if (want[0] === have[0]) score += list.length + key.length;
               if (have[3] === undefined) score++;
             }
           }
           return score;
         }",
    ),
];

/// One block of the generated program (the front-end measurements use the same program).
const CHUNK: &str = r"function chunkN(p, q) {
  var total = 0, items = [1, 2.5, 'three', null, true, , { a: p, 'b': q, [p]: q, m() { return this.a; } }];
  let counter = 0;
  const limit = items.length * 2;
  function inner(x) { return x + counter++ - total * limit / 3 % 2; }
  for (let i = 0; i < limit; i++) {
    if (i & 1) { continue; } else if (i >> 3) { break; }
    total += inner(i) ? items[i % items.length] : -i;
    counter = counter >= 10 ? 0 : counter;
  }
  var add = (a, b) => a + b, twice = v => { return add(v, v); };
  while (counter > 0) { counter -= 1; total = total || twice(counter) && !counter; }
  do { total **= 1; } while (total < 0);
  if (typeof p === 'undefined' || p instanceof inner) { total = void 0; } else { counter = 0; }
  label: for (var j = 0; j < 3; ++j) { if (j == 2) break label; }
  try { if (p) throw new Error('x'); } catch (err) { total = err; } finally { counter = counter || 0; }
  try { total &&= 1; total ||= 2; total ??= 3; } catch { }
  return { total: total, counter, inner, add, gen: function* () { yield total; yield; } };
}
chunkN(1, 2);
";

fn main() {
    if std::env::args().any(|a| a == "--print-js") {
        print_js();
        return;
    }
    let args: Vec<String> = std::env::args().collect();
    let only = args
        .iter()
        .position(|a| a == "--only")
        .and_then(|i| args.get(i + 1).cloned());
    let host_global = args.iter().any(|a| a == "--host-global");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || match only {
            Some(only) => measure_programs(Some(&only), host_global),
            None => measure(),
        })
        .expect("a thread")
        .join()
        .expect("the measurements finish");
}

fn measure() {
    let mut rt = Runtime::new(RuntimeConfig::default()).expect("a runtime");
    // Code size.
    let mut text = String::new();
    let mut n = 0;
    while text.len() < 5 << 20 {
        text.push_str(&CHUNK.replace('N', &n.to_string()));
        n += 1;
    }
    let start = Instant::now();
    let stats = rt.compile_stats(&text).expect("the program compiles");
    let compile = start.elapsed();
    println!(
        "instruction size {} bytes; generated program {} bytes: {} functions, {} instructions ({:.2} per source byte), {} constants, {} sites, {} line entries",
        stats.instruction_size,
        text.len(),
        stats.functions,
        stats.instructions,
        stats.instructions as f64 / text.len() as f64,
        stats.constants,
        stats.sites,
        stats.lines,
    );
    println!(
        "code objects {:.1} MB = {:.2} bytes per source byte; parse + compile {:.0} ms ({:.0} MB/s)",
        stats.bytes as f64 / 1e6,
        stats.bytes as f64 / text.len() as f64,
        compile.as_secs_f64() * 1000.0,
        text.len() as f64 / compile.as_secs_f64() / 1e6,
    );
    rt.collect();
    // The generated program also runs.
    let start = Instant::now();
    let result = rt.eval(&text);
    println!(
        "running the generated program: {:?} in {:.0} ms",
        result.map(|_| ()),
        start.elapsed().as_secs_f64() * 1000.0
    );
    // The time limit: how late after the deadline endless scripts end.
    for source in [
        "for (;;) {}",
        "function f() { f(); } for (;;) { try { f(); } catch (e) {} }",
        // `find` visits every index (the other loops skip holes).
        "var a = []; a.length = 4294967295; a.find(function () {})",
        "var a = []; a.length = 4294967295; Object.setPrototypeOf(a, new String('x')); Array.prototype.join.call(a, '')",
        // Catastrophic backtracking: the matcher runs in slices.
        "/(a*)*b/.test('a'.repeat(40))",
    ] {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("a runtime");
        let limit = Duration::from_millis(100);
        let start = Instant::now();
        rt.set_deadline(Some(start + limit));
        let result = rt.eval(source);
        let late = start.elapsed().saturating_sub(limit);
        println!(
            "time limit 100 ms: {source}: {:?}, {:.2} ms after the deadline",
            result.map(|_| ()),
            late.as_secs_f64() * 1000.0
        );
    }
    measure_programs(None, false);
}

/// The named properties object of the host global: no named property.
#[allow(clippy::unnecessary_wraps, reason = "the signature of the hook")]
fn no_named_property(_: &mut Runtime, _: Gc<Object>, _: PropertyKey) -> VmResult<Option<Property>> {
    Ok(None)
}

/// Makes the global object of `rt` a `Window` (`EventTarget` <- `Window`, a
/// named properties object between `Window.prototype` and
/// `EventTarget.prototype`) with 300 more own properties.
fn host_global(rt: &mut Runtime) -> VmResult<()> {
    let event_target = rt.define_class(ClassSpec::new("EventTarget"))?;
    let window = rt.define_class(ClassSpec::new("Window").parent(event_target))?;
    let named = rt.define_class(ClassSpec::new("WindowProperties").hooks(HostHooks {
        get_own_property: Some(no_named_property),
        ..HostHooks::default()
    }))?;
    let global = rt.global(0)?;
    let base = rt.create_interface(0, event_target)?;
    let interface = rt.create_interface(0, window)?;
    for (name, object) in [("EventTarget", base.object), ("Window", interface.object)] {
        rt.define_value(global, name, object.into(), Attributes::HIDDEN)?;
    }
    let properties =
        rt.new_host_object_with_proto(0, Some(base.prototype), named, HostData::Word(0))?;
    rt.heap_mut()
        .set_prototype_of(interface.prototype, Some(properties))?;
    rt.init_global(0, window, HostData::Word(0))?;
    let proxy = rt.new_window_proxy(0, Some(global))?;
    rt.set_global_this(0, proxy)?;
    rt.eval("for (var k = 0; k < 300; k++) globalThis['p' + k] = k;")
        .map(|_| ())
        .map_err(|error| swb_js::VmError::type_error(error.to_string()))
}

/// The time of the programs (those whose name contains `only`, if given),
/// with a host global object if `host`.
fn measure_programs(only: Option<&str>, host: bool) {
    for (name, source) in PROGRAMS {
        if only.is_some_and(|only| !name.contains(only)) {
            continue;
        }
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("a runtime");
        if host {
            host_global(&mut rt).expect("the host global object");
        }
        rt.eval(source).expect("the program compiles");
        let mut best = Duration::MAX;
        let mut gc = Duration::ZERO;
        let mut collections = 0;
        let mut result = Value::Undefined;
        for _ in 0..5 {
            let before = rt.heap().stats();
            let start = Instant::now();
            result = rt.eval("run()").expect("the program runs");
            if let Some((_, value)) = rt.promise_settlement(result) {
                rt.run_jobs().expect("the jobs run");
                result = rt
                    .promise_settlement(result)
                    .map_or(value, |(_, value)| value);
            }
            let elapsed = start.elapsed();
            if elapsed < best {
                best = elapsed;
                let after = rt.heap().stats();
                gc = after.total_pause.saturating_sub(before.total_pause);
                collections = after.collections - before.collections;
            }
        }
        println!(
            "{name}: {:.1} ms (result {}), GC {:.1} ms in {collections} collections ({:.0} %)",
            best.as_secs_f64() * 1000.0,
            rt.display(result),
            gc.as_secs_f64() * 1000.0,
            gc.as_secs_f64() / best.as_secs_f64() * 100.0,
        );
    }
}

/// Prints the programs as a Node.js script with the same timing (a
/// program that returns a promise is awaited, so its jobs count).
fn print_js() {
    println!("(async function () {{");
    for (name, source) in PROGRAMS {
        println!(
            "await (async function () {{ {source}\n let best = Infinity; let r; for (let k = 0; k < 5; k++) {{ const t = process.hrtime.bigint(); r = run(); if (r instanceof Promise) r = await r; const ms = Number(process.hrtime.bigint() - t) / 1e6; if (ms < best) best = ms; }} console.log({name:?} + ': ' + best.toFixed(1) + ' ms (result ' + r + ')'); }})();"
        );
    }
    println!("}})();");
}
