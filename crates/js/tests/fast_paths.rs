//! The fast paths of M8 feature 11a (ADR 0026 section 16): element reads
//! (`a[i]` and `a[0]` of objects with ordinary elements, also past the end
//! and at holes, with and without elements, getters, proxies, typed arrays
//! and String objects on the prototype chain, arguments objects), `split`
//! (the short path, the cache of recent subjects), the plain-array checks
//! of `concat`, `slice`, `filter` and `map` (`Symbol.species`,
//! `constructor`, `Symbol.isConcatSpreadable`, subclasses, prototype
//! elements), `filter(Boolean)`, `join` of one element, and the shapes of
//! new ordinary functions. Every case runs normally and in the GC stress
//! mode. The expected outputs come from Node.js 22 (a black box), with
//! `print` for `console.log` (arguments joined with spaces after
//! `String`). (Generated from the scripts by running Node.js; edit the
//! cases and the expected text together.) M25 step 3a adds the element writes
//! of arrays and the element reads and writes of typed arrays.

mod common;

use common::check_cases;

/// Element reads of arrays: in range, holes, past the end, elements and getters added to and removed from the prototypes.
#[test]
fn element_reads() {
    check_cases(&INDEX[..1]);
}

/// Element reads through other chains: a proxy, an array, a String object or a typed array as prototype, typed arrays, arguments objects, index-like string keys, a long chain, frozen and sparse arrays.
#[test]
fn element_reads_on_other_chains() {
    check_cases(&INDEX[1..]);
}

/// `split` of subjects seen again (the cache), with limits, many pieces, long subjects, both widths, empty strings and conversions.
#[test]
fn split_paths() {
    check_cases(SPLIT);
}

/// `concat`, `slice`, `filter` and `map` with the plain-array checks: subclasses, an own or inherited `constructor` (also deleted, or an accessor that counts its calls), a changed `Symbol.species` (also a counting getter), `Symbol.isConcatSpreadable` on an array or a prototype (also getters added after the cache was filled), holes with prototype elements, a reduced `length`, sealed arrays; `filter(Boolean)` (also with a replaced global `Boolean`) and `join` of one element (also of array-likes and strings).
#[test]
fn plain_array_methods() {
    check_cases(SPECIES);
}

/// New ordinary functions get their properties in the order and with the attributes of the definitions; later changes stay on their own function; array literals with holes and spreads.
#[test]
fn function_shapes_and_literals() {
    check_cases(CLOSURES);
}

/// Element writes of arrays (`a[i] = v` and `a[0] = v`, ADR 0026 section 16, M25 step 3a): a value replaces an element that is there; holes, the end, the length changed by the key or value expression, negative, fractional and huge indexes; frozen, sealed, non-extensible and non-writable arrays and elements, accessor elements, setters and read-only elements on the prototype, strict mode errors, proxies, arguments objects, String objects, subclasses and sparse arrays.
#[test]
fn element_writes() {
    check_cases(ELEMENT_WRITES);
}

/// Element reads and writes of typed arrays: every element type with the conversions of numbers, strings and objects (also a `valueOf` that runs, throws or changes the array), `BigInt` arrays, indexes that are not elements, detached and resized buffers (fixed-length, length-tracking and offset views, out of bounds and back in), views of one buffer, and loops that mix arrays and typed arrays.
#[test]
fn typed_array_elements() {
    check_cases(TYPED_ELEMENTS);
}

const INDEX: &[(&str, &str)] = &[
    (
        r"var a = [1, , 3]; var i = 0; var r = [];
for (i = 0; i < 5; i++) r.push(String(a[i]));
print(r.join(), a[0], a[1], a[2], a[3], a[-1], a[1.5]);
var parts = 'en'.split('-'); print(parts[0], parts[1], parts[2], 'en-US'.split('-')[1]);
Array.prototype[1] = 'AP'; Object.prototype[3] = 'OP';
r = []; for (i = 0; i < 5; i++) r.push(String(a[i]));
print(r.join(), a[1], a[3], parts[1], parts[3], [][1], ({})[3], ({ length: 0 })[1]);
delete Array.prototype[1]; delete Object.prototype[3];
r = []; for (i = 0; i < 5; i++) r.push(String(a[i]));
print(r.join(), a[1], a[3], parts[1]);
Object.defineProperty(Array.prototype, 2, { get: function () { return 'G' + this.length; }, configurable: true });
print(a[2], [7][2], [7, 8, 9][2], parts[2]);
delete Array.prototype[2];
print([7][2], parts[2]);",
        r"1,undefined,3,undefined,undefined 1 undefined 3 undefined undefined undefined
en undefined undefined US
1,AP,3,OP,undefined AP OP AP OP AP OP undefined
1,undefined,3,undefined,undefined undefined undefined undefined
3 G1 9 G1
undefined undefined",
    ),
    (
        r"var p = new Proxy([], { get: function (t, k) { return typeof k === 'string' ? 'P' + k : undefined; } });
var a = [1, 2]; Object.setPrototypeOf(a, p);
var k = 3; print(a[0], a[1], a[2], a[k], a.length);
var o = Object.create([10, 20, 30]); print(o[0], o[2], o[3], o[k]);
var s = new String('xyz'); var c = Object.create(s); print(c[0], c[2], c[3], s[k - 1], 'xyz'[k - 1], 'xyz'[k]);
var t = new Float64Array([1.5, 2.5]); print(t[0], t[1], t[2], t[k]);
var tp = Object.create(new Int8Array(2)); print(tp[0], tp[1], tp[5], tp[k]);
function f(x, y) { return [arguments[0], arguments[1], arguments[2], arguments[k]].join('|'); }
function g(x, y) { 'use strict'; x = 9; return [arguments[0], arguments[1], arguments[2]].join('|'); }
function h(x) { x = 5; return arguments[0]; }
print(f(1), f(1, 2, 3, 4), g(1, 2), h(1), h());
var table = { '419': 'latam', 'US': 'us' }; var keys = '419-US-150'.split('-');
print(table[keys[0]], table[keys[1]], table[keys[2]], table['419'], table[419]);
var deep = [1]; var chain = deep; for (var n = 0; n < 12; n++) { chain = Object.create(chain); }
print(chain[0], chain[1], chain[k]);
Object.prototype[k] = 'deep'; print(chain[k], deep[k]); delete Object.prototype[k];
var frozen = Object.freeze([1, 2]); print(frozen[0], frozen[1], frozen[2]);
var sparse = []; sparse[100000] = 'far'; print(sparse[100000], sparse[5], sparse.length);",
        r"1 2 P2 P3 2
10 30 undefined undefined
x z undefined z z undefined
1.5 2.5 undefined undefined
0 0 undefined undefined
1||| 1|2|3|4 1|2| 5 undefined
latam us undefined latam latam
1 undefined undefined
deep deep
1 2 undefined
far undefined 100001",
    ),
];

const SPLIT: &[(&str, &str)] = &[(
    r"var rules = ['en-*-*', 'es-*-$americas', '*-*-*', 'zh-Hant-TW', 'a', '', '-', 'x--y-'];
var out = [];
for (var round = 0; round < 4; round++) {
  for (var i = 0; i < rules.length; i++) {
    var p = rules[i].split('-');
    out.push(p.length + ':' + p.join('|'));
    p.push('mutated'); p[0] = 'changed';
  }
}
print(out.slice(0, 8).join(' '));
print(out.slice(24).join(' '));
print('a-b-c'.split('-', 2).join('|'), 'a-b-c'.split('-', 0).length, 'a-b-c'.split('-', 2).join('|'), 'a-b-c'.split('-').join('|'));
var many = []; for (i = 0; i < 40; i++) many.push(i); var text = many.join('-');
for (round = 0; round < 3; round++) { var m = text.split('-'); print(m.length, m[0], m[39], m[17]); }
var long = 'ab-'.repeat(600); print(long.split('-').length, long.split('-')[599], long.split('-')[600] === '');
print('Ā-ā-x'.split('-').join('|'), 'aĀb'.split('Ā').join('|'), 'abc'.split('abcd').length);
print('aXXbXXc'.split('XX').join('|'), 'XX'.split('XX').length, ''.split('').length, ''.split('x').length);
var subjects = []; for (i = 0; i < 600; i++) subjects.push('k' + i + '-v' + i);
var sum = 0; for (round = 0; round < 3; round++) for (i = 0; i < subjects.length; i++) sum += subjects[i].split('-')[1].length;
print(sum);
var obj = { toString: function () { return 'p-q'; } }; print(String.prototype.split.call(obj, '-').join('|'), 'p-q'.split({ toString: function () { return '-'; } }).join('|'));",
    r"3:en|*|* 3:es|*|$americas 3:*|*|* 3:zh|Hant|TW 1:a 1: 2:| 4:x||y|
3:en|*|* 3:es|*|$americas 3:*|*|* 3:zh|Hant|TW 1:a 1: 2:| 4:x||y|
a|b 0 a|b a|b|c
40 0 39 17
40 0 39 17
40 0 39 17
601 ab true
Ā|ā|x a|b 1
a|b|c 2 0 1
6870
p|q p|q",
)];

const SPECIES: &[(&str, &str)] = &[
    (
        r"function show(a) { return (Array.isArray(a) ? 'A' : 'O') + a.length + '[' + Array.prototype.join.call(a, ',') + ']' + (a.constructor === Array ? '' : ':' + (a.constructor && a.constructor.name)); }
var a = [1, , 3];
print(show(a.concat([4, , ], 5)), show([].concat(a)), show(a.slice(0, 5)), show(a.filter(Boolean)), show(a.map(function (x) { return x * 2; })));
class Sub extends Array {}
var s = Sub.from([1, 2, 3]);
print(show(s.concat([4])), show(s.slice(1)), show(s.filter(Boolean)), show(s.map(function (x) { return x; })));
var b = [1, 2]; b.constructor = function Other(n) { this.length = 0; };
b.constructor[Symbol.species] = b.constructor;
print(show(b.concat([3])), show(b.slice(0)));
var c = [5, 6]; Object.defineProperty(c, 'constructor', { get: function () { print('get constructor'); return Array; } });
print(show(c.concat([7])), show(c.slice(1)));
var saved = Array.prototype.constructor;
Array.prototype.constructor = function Weird() {}; Array.prototype.constructor[Symbol.species] = Sub;
print(show([1].concat([2])), show([1, 2].slice(1)), show([0, 1].filter(Boolean)));
Array.prototype.constructor = saved;
print(show([1].concat([2])), show([1, 2].slice(1)));
var desc = Object.getOwnPropertyDescriptor(Array, Symbol.species);
Object.defineProperty(Array, Symbol.species, { get: function () { return Sub; }, configurable: true });
print(show([1].concat([2])), show([3, 4].slice(0)), show([0, 5].filter(Boolean)));
Object.defineProperty(Array, Symbol.species, desc);
print(show([1].concat([2])), show([3, 4].slice(0)));
var spread = [8, 9]; spread[Symbol.isConcatSpreadable] = false; print(show([1].concat(spread)).length, [1].concat(spread)[1] === spread);
Array.prototype[Symbol.isConcatSpreadable] = false; print([1].concat([2]).length, [1].concat([2])[0].length);
delete Array.prototype[Symbol.isConcatSpreadable];
Object.prototype[Symbol.isConcatSpreadable] = false; print([1].concat([2]).length); delete Object.prototype[Symbol.isConcatSpreadable];
var like = { length: 2, 0: 'x', 1: 'y' }; like[Symbol.isConcatSpreadable] = true; print(show([0].concat(like)));
Array.prototype[1] = 'H'; print(show([0, , 2].concat([, 4])), show([, 'b'].slice(0)), show([0, , 2].filter(Boolean)), [, ].join('+'), [, 'x'].join('-'));
delete Array.prototype[1];
print(show(['only'].filter(Boolean)), ['one'].join('-'), [null].join(), [undefined].join(), [].join(), [5].join(), [{ toString: function () { return 'T'; } }].join());
var Bool = Boolean; print(show([0, 'a', '', 1, null, NaN, {}].filter(Bool)), show([1, 0].filter(function (x) { return x; })));",
        r"A6[1,,3,4,,5] A3[1,,3] A3[1,,3] A2[1,3] A3[2,,6]
A4[1,2,3,4]:Sub A2[2,3]:Sub A3[1,2,3]:Sub A3[1,2,3]:Sub
O3[1,2,3]:Other O2[1,2]:Other
get constructor
get constructor
A3[5,6,7] A1[6]
A2[1,2]:Sub A1[2]:Sub A1[1]:Sub
A2[1,2] A1[2]
A2[1,2]:Sub A2[3,4]:Sub A1[5]:Sub
A2[1,2] A2[3,4]
9 true
2 1
2
A3[0,x,y]
A5[0,H,2,,4] A2[,b] A2[H,2]  -x
A1[only] one    5 T
A3[a,1,[object Object]] A1[1]",
    ),
    (
        r"var B = Boolean; Boolean = function (x) { return x == 1; };
print([0, 1, 2].filter(Boolean).join(), [0, 1, 2].filter(B).join());
Boolean = B;
print([0, 1, 2].filter(Boolean).join());
var ap = Array.prototype, ctor = ap.constructor;
delete ap.constructor;
print([1, 2].slice(1).length, [3].concat([4]).length, [1, 0].filter(Boolean).length);
var calls = 0, orig = Object.getOwnPropertyDescriptor(ap, 'constructor') || { value: ctor, writable: true, configurable: true, enumerable: false };
Object.defineProperty(ap, 'constructor', { get: function () { calls++; return Array; }, configurable: true });
[1, 2].slice(1); [1].concat([2]); [1, 0].filter(Boolean); [1].map(function (x) { return x; });
print(calls);
Object.defineProperty(ap, 'constructor', orig); calls = 0; [1, 2].slice(1);
print(calls, ap.constructor === Array);
var sd = Object.getOwnPropertyDescriptor(Array, Symbol.species), n = 0;
Object.defineProperty(Array, Symbol.species, { get: function () { n++; return Array; }, configurable: true });
[1, 2].slice(1); [1].concat([2]); [1, 0].filter(Boolean);
print(n);
Object.defineProperty(Array, Symbol.species, sd);
for (var i = 0; i < 3; i++) [1].concat([2]);
var g = 0;
Object.defineProperty(ap, Symbol.isConcatSpreadable, { get: function () { g++; return true; }, configurable: true });
print([1].concat([2], [3]).join(), g);
delete ap[Symbol.isConcatSpreadable];
for (i = 0; i < 3; i++) [1].concat([2]);
g = 0;
Object.defineProperty(Object.prototype, Symbol.isConcatSpreadable, { get: function () { g++; return true; }, configurable: true });
print([1].concat([2], [3]).join(), g);
delete Object.prototype[Symbol.isConcatSpreadable];
var r = [1, 2, 3, 4]; r.length = 2;
print(r[2], r[1]);
r.length = 4; print(r[2], r[3]);
ap[3] = 'Q'; print(r[3], r[2]); delete ap[3];
var se = Object.seal([1, , 3]);
print(se[1], se[2], se[3], Object.seal([1, 0, 2]).filter(Boolean).join());
print(ap.join.call({ length: 1, 0: 's' }), ap.join.call({ length: 1, get 0() { return 'g'; } }), ap.join.call('a'), ap.join.call('ab'), ap.join.call({ length: 1, 0: 7 }));",
        r"1 1,2
1,2
1 2 1
4
0 true
3
1,2,3 3
1,2,3 3
undefined 2
undefined undefined
Q undefined
undefined 3 undefined 1,2
s g a a,b 7",
    ),
];

const CLOSURES: &[(&str, &str)] = &[(
    r"function own(o) { return Object.getOwnPropertyNames(o).filter(function (n) { return n !== 'arguments' && n !== 'caller'; }).join(); }
function make(i) { return function named(a, b) { return i; }; }
var fs = []; for (var i = 0; i < 5; i++) fs.push(make(i));
var f = fs[3];
print(own(f), f.length, f.name, f.prototype.constructor === f, own(f.prototype));
var d = Object.getOwnPropertyDescriptor(f, 'prototype'); print(d.writable, d.enumerable, d.configurable);
d = Object.getOwnPropertyDescriptor(f, 'name'); print(d.writable, d.enumerable, d.configurable);
d = Object.getOwnPropertyDescriptor(f.prototype, 'constructor'); print(d.writable, d.enumerable, d.configurable);
print(fs[0].prototype !== fs[1].prototype, new fs[2]() instanceof fs[2], fs[4](), Object.keys(f.prototype).length);
f.extra = 1; fs[2].prototype.m = function () { return 'm'; }; print(Object.keys(f).join(), new fs[2]().m(), fs[1].prototype.m);
Object.defineProperty(fs[0], 'name', { value: 'renamed' }); print(fs[0].name, fs[1].name);
fs[1].prototype = null; print(fs[1].prototype, typeof fs[2].prototype, Object.getPrototypeOf(new fs[1]()) === Object.prototype);
var anon = [function () {}, function (x, y, z) {}]; print(anon[0].name === '', anon[1].length, own(anon[1]));
var arrow = function () { return (a) => a; }; print(own(arrow()), 'prototype' in arrow());
function* gen() {} print(own(gen), Object.getPrototypeOf(gen.prototype) === Object.getPrototypeOf(function* () {}).prototype);
var arr = [1, , 3, ...[4, 5], 6]; print(arr.length, 1 in arr, arr.join());
var lit = [1, 2, 3]; lit.push(4); print(lit.length, lit.join(), [[], [1]].length, [ , ].length);",
    r"length,name,prototype 2 named true constructor
true false false
false false true
true false true
true true 4 0
extra m undefined
renamed named
null object true
true 3 length,name,prototype
length,name false
length,name,prototype true
6 false 1,,3,4,5,6
4 1,2,3,4 2 1",
)];

/// (Expected output from Node.js; the sources are in the cases.)
const ELEMENT_WRITES: &[(&str, &str)] = &[
    (
        r"function show(a) { var r = []; for (var i = 0; i < a.length; i++) r.push(i in a ? String(a[i]) : '_'); return r.join() + '/' + a.length; }
var a = [1, 2, 3];
for (var i = 0; i < 3; i++) a[i] = a[i] * 10;
a[0] = 'x'; a[1] = {}; a[1] = null; a[2] = undefined;
print(show(a), a[1], a[2], typeof a[0]);
// holes and the end: general steps
var b = [1, , 3]; b[1] = 'h'; b[3] = 'end'; b[6] = 'far';
print(show(b), b.length);
var c = []; for (var j = 0; j < 5; j++) c[j] = j * j; print(show(c));
// a constant index
var d = [0, 0, 0]; d[0] = 7; d[1] = 8; d[5] = 9; print(show(d));
// negative, fractional, huge and string indexes are not elements
var e = [1, 2]; e[-1] = 'neg'; e[1.5] = 'frac'; e['1'] = 'str'; e[4294967295] = 'big'; e[4294967294] = 'last';
print(Object.keys(e).join(), e.length, e[-1], e[1.5], e[1], e[4294967295]);
// key and value expressions change the array
var f = [1, 2, 3, 4]; f[1] = (f.length = 1, 'v'); print(show(f));
var g = [1, 2, 3]; var k = 2; g[k] = (g.length = 0, 'w'); print(show(g));
var h = [1, 2, 3]; h[(h.length = 0, 1)] = 'z'; print(show(h));
var m = [1, 2, 3]; m[0] = (m.shift(), 'q'); print(show(m));
// an element that the value expression deletes
var n = [1, 2, 3]; n[1] = (delete n[1], 'again'); print(show(n));",
        r"x,null,undefined/3 null undefined string
1,h,3,end,_,_,far/7 7
0,1,4,9,16/5
7,8,0,_,_,9/6
0,1,4294967294,-1,1.5,4294967295 4294967295 neg frac str big
1,v/2
_,_,w/3
_,z/2
q,3/2
1,again,3/3",
    ),
    (
        r"function show(a) { var r = []; for (var i = 0; i < a.length; i++) r.push(i in a ? String(a[i]) : '_'); return r.join() + '/' + a.length; }
var fr = Object.freeze([1, 2, 3]);
fr[0] = 9; fr[5] = 9; print(show(fr), Object.isFrozen(fr));
var se = Object.seal([1, 2, 3]); se[0] = 9; se[3] = 9; print(show(se));
var ne = Object.preventExtensions([1, 2, 3]); ne[1] = 9; ne[3] = 9; print(show(ne));
var nw = [1, 2, 3]; Object.defineProperty(nw, 1, { writable: false }); nw[1] = 9; nw[0] = 8; print(show(nw), nw[1]);
var nl = [1, 2, 3]; Object.defineProperty(nl, 'length', { writable: false }); nl[0] = 9; nl[3] = 9; print(show(nl));
var acc = [1, 2, 3]; var log = [];
Object.defineProperty(acc, 1, { get: function () { log.push('get'); return 'g'; }, set: function (v) { log.push('set ' + v); }, configurable: true });
acc[1] = 'new'; acc[0] = 'plain'; print(log.join(), show(acc));
var pr = [1, , 3]; var plog = '';
Object.defineProperty(Array.prototype, 1, { set: function (v) { plog += 'proto set ' + v + ';'; }, get: function () { return 'pg'; }, configurable: true });
pr[1] = 'hole'; pr[0] = 'own'; var snap = plog + '|' + pr[0] + pr[1] + pr[2] + '|' + pr.length;
delete Array.prototype[1];
print(snap, show(pr));
pr[1] = 'again'; print(show(pr), plog.length);
Object.defineProperty(Array.prototype, 7, { value: 'ro', writable: false, configurable: true });
var q = []; q[7] = 'try'; var qs = show(q) + '|' + q.length; delete Array.prototype[7]; print(qs);
var s1 = []; for (var i = 0; i < 20; i++) s1[i] = i; Object.defineProperty(s1, 3, { value: 'ro', writable: false });
for (var i = 0; i < 6; i++) s1[i] = 'w' + i; print(show(s1).slice(0, 40));
var sparse = []; sparse[1000000] = 1; sparse[0] = 2; sparse[1000000] = 3; print(Object.keys(sparse).join(), sparse.length);",
        r"1,2,3/3 true
9,2,3/3
1,9,3/3
8,2,3/3 2
9,2,3/3
set new plain,g,3/3
proto set hole;|ownpg3|3 own,_,3/3
own,again,3/3 15
/0|0
w0,w1,w2,ro,w4,w5,6,7,8,9,10,11,12,13,14
0,1000000 1000001",
    ),
    (
        r"'use strict';
var fr = Object.freeze([1, 2, 3]);
function t(f) { try { f(); return 'no error'; } catch (e) { return e.constructor.name + ': ' + e.message; } }
print(t(function () { fr[0] = 9; }));
print(t(function () { fr[3] = 9; }));
var nw = [1, 2, 3]; Object.defineProperty(nw, 1, { writable: false });
print(t(function () { nw[1] = 9; }), t(function () { nw[0] = 9; }));
var se = Object.seal([1, 2]); print(t(function () { se[0] = 5; }), t(function () { se[2] = 5; }));
var acc = [1]; Object.defineProperty(acc, 0, { get: function () { return 1; }, configurable: true });
print(t(function () { acc[0] = 2; }));
var nl = [1, 2]; Object.defineProperty(nl, 'length', { writable: false });
print(t(function () { nl[0] = 5; }), t(function () { nl[2] = 5; }));
var ne = Object.preventExtensions([1, , 3]); print(t(function () { ne[1] = 5; }), t(function () { ne[0] = 5; }));",
        r"TypeError: Cannot assign to read only property '0' of object '[object Array]'
TypeError: Cannot add property 3, object is not extensible
TypeError: Cannot assign to read only property '1' of object '[object Array]' no error
no error TypeError: Cannot add property 2, object is not extensible
TypeError: Cannot set property 0 of [object Array] which has only a getter
no error TypeError: Cannot assign to read only property 'length' of object '[object Array]'
TypeError: Cannot add property 1, object is not extensible no error",
    ),
    (
        r"var log = [];
var p = new Proxy([1, 2, 3], { set: function (t, k, v, r) { log.push('set ' + String(k) + '=' + v); t[k] = v; return true; }, get: function (t, k) { log.push('get ' + String(k)); return t[k]; } });
p[0] = 'a'; p[5] = 'b'; var x = p[0]; var i = 1; p[i] = 'c'; x = p[i];
print(log.join(), p.length);
var pr = Object.create([1, 2, 3]); pr[0] = 'own'; print(Object.keys(pr).join(), pr[0], Object.getPrototypeOf(pr)[0]);
var obj = { 0: 'a', 1: 'b', length: 2 }; obj[0] = 'x'; obj[2] = 'y'; print(JSON.stringify(obj));
function args(a, b) { arguments[0] = 'A'; arguments[1] = 'B'; var i = 0; arguments[i] = a + '!'; return [a, b, arguments[0], arguments[1]].join(); }
print(args(1, 2), args(1));
function sargs(a, b) { 'use strict'; arguments[0] = 'A'; var i = 1; arguments[i] = 'B'; return [a, b, arguments[0], arguments[1]].join(); }
print(sargs(1, 2));
var so = new String('abc'); so[0] = 'z'; so[5] = 'q'; var j = 1; so[j] = 'w'; print(String(so), so[5], so.length);
var seen = []; var ws = { get 0() { return 'g'; }, set 0(v) { seen.push(v); } }; ws[0] = 1; var z = 0; ws[z] = 2; print(seen.join(), ws[0]);
class A extends Array {} var sub = new A(); sub[0] = 1; sub[1] = 2; sub[0] = 3; print(sub.length, sub.join(), sub instanceof A);
var arrLike = Array.prototype.slice.call({ 0: 'a', length: 1 }); arrLike[0] = 'b'; print(arrLike.join());
var ex = [1, 2, 3]; ex.foo = 'bar'; ex[1] = 'two'; print(JSON.stringify(ex), ex.foo);
var long = new Array(100000); long[99999] = 1; long[0] = 2; long[50000] = 3; print(Object.keys(long).join(), long.length);",
        r#"set 0=a,set 5=b,get 0,set 1=c,get 1 6
0 own 1
{"0":"x","1":"b","2":"y","length":2}
A!,B,A!,B A!,,A!,B
1,2,A,B
abc q 3
1,2 g
2 3,2 true
b
[1,"two",3] bar
0,50000,99999 100000"#,
    ),
];

/// (Expected output from Node.js; the sources are in the cases.)
const TYPED_ELEMENTS: &[(&str, &str)] = &[
    (
        r"function show(t) { return Array.prototype.join.call(t); }
var u8 = new Uint8Array(4); u8[0] = 300; u8[1] = -1; u8[2] = 1.9; u8[3] = '7'; print(show(u8));
var i = 0; u8[i] = 255.5; u8[i + 1] = NaN; u8[i + 2] = Infinity; u8[i + 3] = null; print(show(u8));
var c8 = new Uint8ClampedArray(5); c8[0] = 300; c8[1] = -5; c8[2] = 1.5; c8[3] = 2.5; c8[4] = 0.5; print(show(c8));
for (i = 0; i < 5; i++) c8[i] = c8[i] + 0.5; print(show(c8));
var i8 = new Int8Array(3); i8[0] = 200; i8[1] = -129; i8[2] = 127.9; print(show(i8));
var i16 = new Int16Array(2); i16[0] = 40000; i16[1] = -40000; print(show(i16));
var u32 = new Uint32Array(2); u32[0] = -1; u32[1] = 4294967296 + 5; print(show(u32));
var i32 = new Int32Array(2); i32[0] = 2147483648; i32[1] = 1e20; print(show(i32));
var f32 = new Float32Array(3); f32[0] = 0.1; f32[1] = 16777217; f32[2] = 1e40; print(show(f32));
var f64 = new Float64Array(3); f64[0] = 0.1; f64[1] = -0; f64[2] = NaN; print(show(f64), Object.is(f64[1], -0));
for (i = 0; i < 3; i++) f64[i] = f64[i] * 2; print(show(f64));
// values that need a conversion by the runtime
var log = []; var o = { valueOf: function () { log.push('valueOf'); return 5; } };
u8[0] = o; u8[1] = '12'; u8[2] = true; u8[3] = undefined; print(show(u8), log.join());
var thrower = { valueOf: function () { throw new Error('conv'); } };
try { u8[0] = thrower; } catch (e) { print(e.message, show(u8)); }
try { var s = Symbol(); u8[0] = s; } catch (e) { print(e.constructor.name); }
try { u8[0] = 1n; } catch (e) { print(e.constructor.name); }
// BigInt arrays
var b64 = new BigInt64Array(2); b64[0] = 5n; b64[1] = -(2n ** 63n) - 1n; print(show(b64));
try { b64[0] = 1; } catch (e) { print(e.constructor.name); }
try { b64[0] = '3'; print(show(b64)); } catch (e) { print(e.constructor.name); }
var bu = new BigUint64Array(1); bu[0] = -1n; print(show(bu));
// indexes that are not elements are ignored
var t = new Uint8Array(3); t[3] = 1; t[-1] = 1; t[1.5] = 1; t['-0'] = 1; t['4294967295'] = 1; t[1e300] = 1; t[NaN] = 1; t.foo = 'x'; t['01'] = 'y';
print(show(t), t[3], t[-1], t[1.5], t['01'], t.foo, Object.keys(t).join());
// the result of the assignment
var r = (t[0] = 300); print(r, t[0], (t[9] = 'out'), (t[1] = o));
var big = new Uint8Array(1 << 16); for (i = 0; i < big.length; i++) big[i] = i; var sum = 0; for (i = 0; i < big.length; i++) sum += big[i]; print(sum);",
        r"44,255,1,7
255,0,0,0
255,0,2,2,0
255,0,2,2,0
-56,127,127
-25536,25536
4294967295,5
-2147483648,1661992960
0.10000000149011612,16777216,Infinity
0.1,0,NaN true
0.2,0,NaN
5,12,1,0 valueOf
conv 5,12,1,0
TypeError
TypeError
5,9223372036854775807
TypeError
3,9223372036854775807
18446744073709551615
0,0,0 undefined undefined undefined y x 0,1,2,foo,01
300 44 out [object Object]
8355840",
    ),
    (
        r"function show(t) { return Array.prototype.join.call(t); }
// a detached buffer
var buf = new ArrayBuffer(8); var t = new Uint8Array(buf); t[0] = 1; t[7] = 2;
buf.transfer();
t[0] = 5; var i = 0; t[i] = 6; print(t[0], t[i], t.length, buf.byteLength, t[7]);
// out of bounds after a shrink of a resizable buffer
var rb = new ArrayBuffer(8, { maxByteLength: 16 });
var fixed = new Uint8Array(rb, 4, 4); var track = new Uint8Array(rb); var off = new Uint8Array(rb, 6);
for (i = 0; i < 8; i++) track[i] = i + 1;
print(show(fixed), show(track), show(off));
rb.resize(6);
print(fixed.length, fixed[0], fixed[1], track.length, show(track), off.length, show(off));
fixed[0] = 99; fixed[i] = 99; track[5] = 77; track[6] = 77; off[0] = 55; i = 7; track[i] = 66;
print(fixed[0], show(track), off[0]);
rb.resize(12);
print(fixed.length, show(fixed), track.length, show(track), off.length);
track[11] = 9; fixed[3] = 8; print(show(track));
// length changes while a loop runs over a typed array
var rb2 = new ArrayBuffer(4, { maxByteLength: 8 }); var tr = new Uint8Array(rb2); var seen = [];
for (i = 0; i < 6; i++) { if (i === 2) rb2.resize(8); if (i === 4) rb2.resize(1); tr[i] = 10 + i; seen.push(tr[i]); }
print(seen.join(), tr.length, show(tr));
// views with offsets and shared buffers
var base = new ArrayBuffer(8); var a = new Uint8Array(base, 2, 4); var w = new Uint16Array(base, 0, 4);
a[0] = 0xff; a[1] = 0x01; w[0] = 0x1234; w[3] = 0xabcd; print(show(new Uint8Array(base)), a[0], a[3], w[1], w[3]);
var dv = new DataView(base); dv.setUint8(0, 7); print(a[0], w[0], dv.getUint8(0));
// subarray and set
var s = new Float64Array([1, 2, 3, 4]); var sub = s.subarray(1, 3); sub[0] = 20; sub[1] = 30; sub[2] = 40; print(show(s), sub.length);",
        r"undefined undefined 0 0 undefined
5,6,7,8 1,2,3,4,5,6,7,8 7,8
0 undefined undefined 6 1,2,3,4,5,6 0 
undefined 1,2,3,4,5,77 undefined
4 5,77,0,0 12 1,2,3,4,5,77,0,0,0,0,0,0 6
1,2,3,4,5,77,0,8,0,0,0,9
10,11,12,13,, 1 10
52,18,255,1,0,0,205,171 255 0 511 43981
255 4615 7
1,20,30,4 2",
    ),
    (
        r"var a = new Int8Array([1, -2, 127, -128]); var r = []; for (var i = 0; i < 6; i++) r.push(a[i]); print(r.join(), a[-1], a[1.5], a['1'], a[4], a[100000]);
var f = new Float32Array([0.5, -0, NaN, Infinity]); r = []; for (i = 0; i < 4; i++) r.push(Object.is(f[i], -0) ? '-0' : f[i]); print(r.join());
var b = new BigInt64Array([1n, -2n]); print(b[0], b[1], typeof b[0], b[2], b[0] === b[0]);
var u = new Uint32Array([4294967295, 0]); print(u[0], u[1], typeof u[0]);
var d = new Float64Array([0.1, 1e300, 5e-324]); print(d[0], d[1], d[2]);
print(a[0] + a[1], a[2] * 2, a[3] - 1);
Uint8Array.prototype[7] = 'proto'; Object.prototype[8] = 'op';
var t = new Uint8Array(2); print(t[2], t[7], t[8], 7 in t, 2 in t, t.hasOwnProperty(7));
delete Uint8Array.prototype[7]; delete Object.prototype[8];
var id = 5; var arr = new Uint16Array(10); for (i = 0; i < 10; i++) arr[i] = i * 1000; print(arr[id], arr[id + 4], arr[id + 5]);
var rb = new ArrayBuffer(4, { maxByteLength: 8 }); var tr = new Uint8Array(rb); tr[3] = 3; rb.resize(2); print(tr[3], tr.length); rb.resize(8); print(tr[3], tr.length);
var buf = new ArrayBuffer(4); var dt = new Uint8Array(buf); dt[1] = 5; var k = 1; print(dt[k]); buf.transfer(); print(dt[k], dt[0], dt.length);
class MyT extends Uint8Array {} var m = new MyT(3); m[0] = 4; print(m[0], m[1], m[3]);
var ta = new Uint8Array(3); try { Object.defineProperty(ta, 5, { value: 1 }); } catch (e) { print(e.constructor.name); } print(ta[5]);",
        r"1,-2,127,-128,, undefined undefined -2 undefined undefined
0.5,-0,NaN,Infinity
1 -2 bigint undefined true
4294967295 0 number
0.1 1e+300 5e-324
-1 254 -129
undefined undefined undefined false false false
5000 9000 undefined
undefined 2
0 8
5
undefined undefined 0
4 0 undefined
TypeError
undefined",
    ),
    (
        r"// loops that read and write arrays and typed arrays, with values of every kind
var n = 2000; var a = []; for (var i = 0; i < n; i++) a[i] = i;
for (i = 0; i < n; i++) a[i] = a[i] + 1;
for (i = 0; i < n; i += 3) a[i] = 'str' + i;
for (i = 0; i < n; i += 5) a[i] = i / 2;
for (i = 0; i < n; i += 7) a[i] = null;
for (i = 0; i < n; i += 11) a[i] = { v: i };
for (i = 0; i < n; i += 13) a[i] = [i];
for (i = 0; i < n; i += 17) a[i] = undefined;
var h = 0; for (i = 0; i < n; i++) { var v = a[i]; h = (h * 31 + (typeof v === 'object' ? (v === null ? 1 : 2) : typeof v === 'string' ? v.length : typeof v === 'undefined' ? 3 : (v | 0))) | 0; }
print(h);
var f = new Float64Array(n); for (i = 0; i < n; i++) f[i] = i * 0.5; for (i = 0; i < n; i++) f[i] = f[i] * 2 + 1; var fs = 0; for (i = 0; i < n; i++) fs += f[i]; print(fs);
var u = new Uint8Array(n); for (i = 0; i < n; i++) u[i] = u[i] + i; var us = 0; for (i = 0; i < n; i++) us += u[i]; print(us);
var m = new Int32Array(16); for (i = 0; i < 16; i++) m[i] = i * 3 - 20; var tmp = new Int32Array(16);
for (var r = 0; r < 4; r++) { for (i = 0; i < 4; i++) for (var j = 0; j < 4; j++) { var s = 0; for (var k = 0; k < 4; k++) s += m[i * 4 + k] * m[k * 4 + j]; tmp[i * 4 + j] = s & 0xffff; } for (i = 0; i < 16; i++) m[i] = tmp[i]; }
print(Array.prototype.join.call(m));",
        r"-733463629
2001000
250008
0,32768,0,32768,0,32768,0,32768,0,32768,0,32768,0,32768,0,32768",
    ),
];
