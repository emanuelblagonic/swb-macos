//! Conditions that jump by themselves (ADR 0199). A script makes random conditions
//! of comparisons, constants, `!`, `&&`, `||`, `,` and calls that note their order, and runs each as the
//! test of every statement and operator that has one, and as a value (`!!(c)`), which the
//! instructions of the operators compute. Results and notes must be the same. The table of the
//! comparisons comes from the definitions of the operators.

mod common;

use common::check_cases;

#[test]
fn conditions_jump_as_their_values_say() {
    check_cases(&[
        (RANDOM, "3000 conditions"),
        (TABLE, "ok"),
        (SHAPES, SHAPES_RESULT),
    ]);
}

const RANDOM: &str = r"
var seed = 7;
function random(n) { seed = Math.imul(seed ^ seed >>> 15, 0x2c1b3c6d) + 0x9e3779b9 | 0; return ((seed ^ seed >>> 13) >>> 0) % n; }
function pick(list) { return list[random(list.length)]; }
var notes = [];
var object = {}, symbol = Symbol(), values = [undefined, null, true, false, 0, -0, 1, -1, 2, 1.5, NaN, 2147483648, '', 'a', '1', 'null', object, {}, symbol, 1n, 0n, 9007199254740993n];
function t(i) { notes.push(i); return values[i]; }
function s(i, v) { notes.push(-1 - i); locals[i] = v; return v; }
var locals = [0, 1];
var constants = ['null', 'void 0', '0', '-0', '1', '-1', '2', '1.5', '2147483648', '-2147483648', 'NaN', 'true', 'false', 'undefined', '\'a\'', '(1)', '(null)', '!0', '!1', '1n', 'void t(3)'];
function atom() { return pick(['t(' + random(values.length) + ')', 'x', 'y', 'c', pick(constants)]); }
function condition(depth) {
  switch (depth ? random(9) : random(3)) {
    case 0: return atom();
    case 1: case 2: {
      var a = atom(), b = atom(), op = pick(['===', '!==', '===', '!==', '==', '!=', '<', '<=', '>', '>=']);
      // (A symbol has no number and an object is made a string for `<`.)
      if (op[0] == '<' || op[0] == '>') { a = '+(' + a + ' === 1)'; }
      return a + ' ' + op + ' ' + b.replace(/^t\(18\)$/, '3').replace(/^[xyc]$/, function (n) { return op[0] == '<' || op[0] == '>' ? '1' : n; });
    }
    case 3: return '!(' + condition(depth - 1) + ')';
    case 4: return '(' + condition(depth - 1) + ' && ' + condition(depth - 1) + ')';
    case 5: return '(' + condition(depth - 1) + ' || ' + condition(depth - 1) + ')';
    case 6: return '(' + condition(depth - 1) + ' && ' + condition(depth - 1) + ' && ' + condition(depth - 1) + ')';
    case 7: return '(t(1), ' + condition(depth - 1) + ')';
    default: return '((x = ' + atom() + ') ' + pick(['===', '!==', '==']) + ' ' + atom() + ' || (y = x, ' + condition(depth - 1) + '))';
  }
}
var forms = [
  'return !!(C);',
  'if (C) return true; return false;',
  'if (C) { return true; } else { return false; }',
  'if (!(C)) return false; return true;',
  'return (C) ? true : false;',
  'var r = false; (C) && (r = true); return r;',
  'var r = true; (C) || (r = false); return r;',
  'var r; (C) ? r = true : r = false; return r;',
  'while (C) return true; return false;',
  'for (; C;) return true; return false;',
  'var n = 0; do { if (n) return true; n++; } while (C); return false;',
  'switch (true) { case !!(C): return true; } return false;',
  'var f = function () { return x; }; if (C) return Object.is(f(), x); return false;',
];
var count = 0;
for (; count < 3000; count++) {
  var c = condition(3), first;
  var start = [random(values.length), random(values.length), random(values.length)];
  forms.forEach(function (form, i) {
    notes = [];
    var f = Function('c', 't', 'x', 'y', form.replace('C', function () { return c; }));
    var result;
    try { result = f(values[start[0]], t, values[start[1]], values[start[2]]); } catch (e) { result = e.name; }
    result = String(result) + ' ' + notes.join();
    if (!i) first = result;
    else if (result !== first) throw new Error(c + '\n' + form + '\n' + result + ' not ' + first);
  });
}
print(count + ' conditions');
";

const TABLE: &str = r"
function same(a, b) { // IsStrictlyEqual from its definition
  if (typeof a !== typeof b) return false;
  if (typeof a === 'number') return a >= b && a <= b;
  return Object.is(a, b);
}
var values = [undefined, null, true, false, 0, -0, 1, -1, 1.5, NaN, 'a', '', '1', {}, Symbol(), 1n, 2147483647, -2147483648];
var texts = { 'null': null, 'void 0': undefined, '0': 0, '-0': 0, '1': 1, '-1': -1, '2147483647': 2147483647, '-2147483648': -2147483648, '1.5': 1.5 };
var bad = [];
for (var text in texts) {
  var tests = Function('x', 'var r = 0; if (x === T) r |= 1; if (T === x) r |= 2; if (x !== T); else r |= 4; if (T !== x); else r |= 8; switch (x) { case T: r |= 16; } while (!(x !== T)) { r |= 32; break; } return r;'.replaceAll('T', '(' + text + ')'));
  values.forEach(function (x) {
    if (tests(x) !== (same(x, texts[text]) ? 63 : 0)) bad.push(text + ' ' + String(x));
  });
}
var nullish = Function('x', 'var r = 0; if (x == null) r |= 1; if (void 0 == x) r |= 2; if (x != void 0); else r |= 4; if (null != x); else r |= 8; return r;');
values.forEach(function (x) { if (nullish(x) !== (x === undefined || x === null ? 15 : 0)) bad.push('null ' + String(x)); });
print(bad.join() || 'ok');
";

/// Values of `switch`, of loops whose test is a constant, of a call of a captured function (`this`),
/// and of functions that end without a value.
const SHAPES: &str = r"
var r = [];
function kind(x) { switch (x) { case 1: return 'one'; case '1': return 'text'; case null: return 'null'; case void 0: return 'undefined'; case -1: case 2: return 'two'; default: return 'other'; } }
r.push([1, 1.0, '1', null, undefined, -1, 2, 3, NaN, '2'].map(kind).join());
r.push((function () { 'use strict'; function f() { return this; } return function () { return f(); }; })()());
r.push((function () { function f() { return this === globalThis; } return function () { return f(); }; })()());
r.push((function () {})(), (function () { return; })(), (function () { try { return; } finally { r.push('finally'); } })());
r.push(new (class A { constructor() { return; } })().constructor.name, new (class B extends Object { constructor() { super(); return; } })().constructor.name);
r.push([...(function* () { yield 1; return; })()].join(), (function* () {})().next().done);
var n = 0; while (!0) { if (++n > 3) break; } do { n++; } while (0); do { n++; } while (!1 && n < 9); for (; 1;) { n++; break; }
r.push(n); if (0) r.push('no'); if (!1) r.push('no'); if (NaN) r.push('no'); if (1) r.push('yes');
var late; (function () { late = function () { return missing(); }; let missing2 = 1; })();
try { late(); } catch (e) { r.push(e.message); }
try { (function () { var g = 1; return function () { return g(); }; })()(); } catch (e) { r.push(e.message); }
try { (function () { var h = function () { return z(); }; h(); let z = 1; })(); } catch (e) { r.push(e.message); }
print(r.join('|'));
";
const SHAPES_RESULT: &str = "one,one,text,null,undefined,two,two,other,other,other||true|finally||||A|B|1|true|7|yes|missing is not defined|g is not a function|Cannot access 'z' before initialization";
