# ADR 0185: Effects in shader expressions, for Apple's GLSL compiler

- Status: accepted (2026-12-24)
- Applies to: `crates/glsl/src/emit/effects.rs`,
  `crates/glsl/src/emit/lower.rs`, `crates/glsl/src/emit/mod.rs`,
  `crates/glsl/src/emit/apple.rs`, `crates/glsl/src/emit/expr.rs`,
  `crates/swb/tests/gpu_process_shader_effects.rs`
- Amends: ADR 0179 section 6 (the GLSL 4.10 dialect gets one more
  difference), ADR 0180 (its open point on `&&`, `||` and `?:`), ADR 0061
  section 5 (a rewrite of `?:` and of the short-circuit operators was "not
  done": it is done for the GLSL 4.10 dialect only)

## Context

On macOS the emitter writes GLSL 4.10 for Apple's compiler (ADR 0179).
GLSL ES 3.00 says in which order an expression is evaluated and which
operands are skipped:

- §5.8: the left side of an assignment before the right side.
- §5.9: `a && b` evaluates `b` only if `a` is true, `a || b` only if `a`
  is false, `c ? a : b` only one of `a` and `b`; the sequence operator
  from left to right.
- §6.1.1: the arguments of a call once, in order, from left to right. An
  `inout` argument gives a value at the call and a place for the copy
  back.

Apple's compiler does not keep these rules when the operand has an
**effect**: an assignment, `++`, `--`, or a call of a function that writes
a global, has an `out` or `inout` parameter, or runs `discard`. Measured
with the binary of commit a273dbfe on macOS 26 (Apple M1 Max), on Apple's
software renderer and on the M1 renderer, with 123 shaders of our own
(below):

1. **`&&` and `||`**: the right operand runs also when the left operand
   gives the result. On the software renderer in every place. On the M1
   renderer in every place but the condition of `if`, `while`, `do` and
   `for` (a declaration in a condition is wrong there too).
2. **`.length()`**: the object is not evaluated (`(a = b).length()` does
   not assign). Both renderers.
3. **The index of an `inout` argument** (`f(v[g()])`) is evaluated twice
   on the M1 renderer, once for the read and once for the copy back. This
   is the cause of the one failure of `vector-dynamic-indexing`.
4. **`?:` without a result** (GLSL ES 1.00 has it for calls of `void`
   functions) does not compile: "void not allowed except as return type".
   With a constant condition it compiles.
5. **The index of an `out` or `inout` argument** is evaluated after the
   other arguments and after the body: `set(a[n++], n + 1)` passes 1, not
   2, and `set(a[g])` writes `a[2]` when the body sets `g` to 2 (§6.1.1
   gives the order; found by a review after the first version, both
   renderers). The place also changes with an effect of another argument
   (`add(a[n], n++ + 5)`) and with the copy back to an earlier one
   (`f(n, a[n])` with two `out` parameters); there the two renderers
   differ from each other.
6. **Order**: in a few forms a read of a variable sees the write of an
   operand to its right (`f(i, c ? (i = 4) : 0)` passes 4 twice).

`?:` with a result evaluated only the chosen branch, in each of 20 forms
on both renderers. The sentence of ADR 0180 and of the roadmap that both
branches always run was not reproduced.

The results at that commit: of the 123 shaders, 49 were wrong on the
software renderer and 41 on the M1 renderer (4 of them did not compile).
Eight Khronos pages failed on one or both renderers (the table below).

## Decision

For the dialect `AppleGl410` only, the emitter writes an expression that
Apple's compiler evaluates wrongly as statements, with temporaries and
`if`. The GLSL ES 3.00 text of Linux does not change by one byte: the
texts of all recorded shaders in that dialect (2,328) were compared with
those of commit a273dbfe.

### 1. Which expressions (`effects.rs`)

Each expression gets three facts in one pass over the tree (the operands
of a node come before it in the arena, so the pass needs no stack):

- **effect**: it or an operand has an effect. The effects of the user
  functions are found once: one walk over each body, then a work list over
  the calls (the checker refused recursion). A function without a
  definition counts as one with an effect. `modf` writes its second
  argument.
- **unfold**: it must be written as statements. These are: `&&` and `||`
  with an effect in the right operand; `?:` with an effect in a branch;
  `?:` without a result; `.length()` of an object with an effect; a call
  with an `out` or `inout` argument that has an effect, or an index that
  is not stable when the function or another argument has an effect, or
  another argument is `out` or `inout` too; an assignment with an
  effect in its left side, unless the right side is stable; and every
  expression with such an operand.
- **stable**: its value cannot change while the shader runs: literals,
  constants, uniforms, inputs, `const` parameters, and operators,
  constructors and built-in functions of those.

A shader in which no expression has **unfold** is written by the old
code, so its text is the same as before. The recorded shaders of
`crates/glsl/tests/data`, each in a WebGL 2 and in a WebGL 1 context, give
2,334 emitted texts. 31 of them change: 29 from the Khronos pages that
test these expressions, and the 2 recorded shaders with a `?:` without a
result. 2,303 texts are the same byte for byte (compared with the texts of
commit a273dbfe). A unit test counts the shaders with such an expression,
and the driver test of the recorded shaders
(`crates/swb/tests/gpu_process_shaders.rs`) compiles and links all of them
on Apple's software renderer.

`?:` with a result is written as statements although the measurements
found no defect in its branches: a branch can hold an expression that
needs statements (`c ? (a && f()) : b`), and those statements must run
only for that branch. One rule for every `?:` with an effect in a branch
is simpler than two, and the forms that we did not measure are then safe
too.

### 2. The statements (`lower.rs`)

| Expression | Text |
|---|---|
| `a && b` | `bool _w0 = a; if (_w0) { _w0 = b; }` |
| `a \|\| b` | `bool _w0 = a; if (!_w0) { _w0 = b; }` |
| `c ? a : b` | `T _w0; if (c) { _w0 = a; } else { _w0 = b; }` |
| `x.length()` | `x;` and the size as a literal |
| `f(v[g()])`, `out` or `inout` | `int _w0 = g(); f(v[_w0]);` |
| `f(v[i])`, `out` or `inout`, the body writes a global | `int _w0 = i; f(v[_w0]);` |
| `v[n++] = e` | `int _w0 = n++; v[_w0] = e;` |

A chain `a && b && c` uses one temporary. A statement that needs no value
has no temporary: `a && f();` is `if (a) { f(); }`, and a branch that
does nothing is left out.

The order is that of the specification, and left to right where the
specification gives none:

- An operand that stands before an operand with statements gets a
  temporary (`T _w1 = operand;`), so that its value is the one from
  before the statements. A stable operand keeps its text.
- A place (the left side of an assignment, the operand of `++` and `--`,
  an `out` or `inout` argument, an array that is indexed) keeps its text;
  each of its indices that is not stable goes into a temporary. So the
  left side is fixed before the right side runs (§5.8).
- A compound assignment whose right side has statements reads the left
  side first: `x += e` is `T _w0 = x; …; x = _w0 + e;`.
- An `inout` argument before an argument with statements is read into a
  temporary, which the call gets; the copy back follows the call
  (`T _w1 = v[_w0]; f(_w1, …); v[_w0] = _w1;`). The specification leaves
  the order of the copies back open.
- A sampler and a uniform block cannot be copied; they keep their text.

The type of a temporary is the type of the expression from the checks,
with arrays and structs. The precision qualifiers need nothing in GLSL
4.10.

### 3. Statements that hold such an expression

- A declaration is written declarator by declarator, each after its
  statements. `return`, `if` and `switch` get the statements before them;
  an `else if` goes into a block.
- `while (c)` is `while (true) { …; if (!c) { break; } body }`. A
  declaration in the condition is declared in the loop.
- `do body while (c)` is `while (true) { body …; if (!c) { break; } }`.
  With a `continue` in the body a flag carries the test to the start:
  `bool _w0 = false; while (true) { if (_w0) { …test… } _w0 = true; body }`.
- `for`: an initializer with statements goes into a block before the
  loop. A condition with statements is tested at the start of the body. A
  third expression with statements stands at the end of the body; with a
  `continue` in the body it stands at the start, behind the same flag.

A loop whose condition and third expression have no such expression
keeps its form, so the loops that the GLSL ES 1.00 checker accepts and
those that a driver unrolls stay simple loops.

### 4. Names and bounds

The temporaries are `_w` and a number, counted for a shader. No other
emitted name starts with `_w`, and every name of the page is written with
another prefix (ADR 0061 section 5), so they cannot meet.

One machine writes an expression of any depth without the Rust stack: a
stack of steps and a stack of texts. Each node adds a bounded number of
lines, so the text is linear in the tree. The limits of ADR 0061 hold.
The hostile tests have chains of 20,000 terms and nests as deep as the
parser allows.

### 5. Tests

- The text of each form: `crates/glsl/src/emit/lower/tests.rs`.
- The values on the driver: `crates/swb/tests/gpu_process_shader_effects.rs`
  draws 123 shaders in the GPU process and reads four values from a
  pixel. The expected values are calculated from the specification. The
  test runs on Apple's software renderer; an ignored test runs the same
  on the M1 renderer by hand. Both pass. With the statements turned off,
  they fail for 49 and for 41 shaders. The same shaders ran as a page in
  Chrome 159 and in the headless browser on both renderers.

- `left-effect-*` in the same test: `v[n++] = float(n)` (2026-12-24, found by
  a review). Apple's compiler evaluates the index after the right side on
  both renderers, for an element, a swizzle and a call; Chrome 159 before
  it. An index that only reads (`a[i] = i++`) Chrome reads after the right
  side too, and swb leaves it as it is.

## Results

The 123 shaders: wrong before on the software renderer 49, on the M1
renderer 41; after 0 and 0.

The Khronos pages (PASS/FAIL lines of a page), before and after:

| Page | Software before | after | M1 before | after | Chrome 159 |
|---|---|---|---|---|---|
| `glsl/bugs/sequence-operator-evaluation-order` | 2/2 | 4/0 | 2/2 | 4/0 | 4/0 |
| `glsl/misc/shader-with-short-circuiting-operators` | 15/14 | 29/0 | 27/2 | 29/0 | 29/0 |
| `glsl3/array-in-complex-expression` | 3/2 | 5/0 | 3/2 | 5/0 | 5/0 |
| `glsl3/array-length-side-effects` | 2/2 | 4/0 | 2/2 | 4/0 | 4/0 |
| `glsl3/loops-with-side-effects` | 7/3 | 10/0 | 9/1 | 10/0 | 10/0 |
| `glsl3/short-circuiting-in-loop-condition` | 6/5 | 11/0 | 9/2 | 11/0 | 11/0 |
| `glsl3/tricky-loop-conditions` | 41/4 | 45/0 | 43/2 | 45/0 | 45/0 |
| `glsl3/vector-dynamic-indexing` | 15/0 | 15/0 | 14/1 | 15/0 | 15/0 |

All pages of `conformance/glsl` (316) and `conformance2/glsl3` (60), pages
that pass: software renderer 313 and 54 before, 315 and 59 after; M1
renderer 313 and 54 before, 315 and 60 after. No page that passed before
fails. (In each run of all pages one page did not load a script, because
the lookup of the server's name failed; each such page passed three times
alone.) What still fails: `shader-with-double-underscore` (Chrome fails it
too) and, on the software renderer, `texture-bias`.

## Differences from Chrome

In 11 of the 138 shaders (123 at first) Chrome 159 on macOS gives other
values. In each,
an operand writes a variable that an operand to its left reads, and
Chrome reads the variable after the write:

- arguments: `f(i, c ? (i = 4) : 0)`, also with an `inout` or `out` first
  argument, a struct and an array, and `add(a[n], n++ + 5)` (§6.1.1 gives
  the order);
- the left side of an assignment: `a[i] = c ? (i = 2) : 0` (§5.8 gives the
  order);
- the operands of `+`, the two indices of `m[i][j]`, and the read of
  `x += c ? (x = 5) : 0` (the specification gives no order; swb keeps left
  to right).

An argument list without statements (`f(i, i = 3, i)`) keeps its text, and
Apple's compiler and Chrome give the same values.

Four more shaders Chrome cannot run: the link of a `?:` without a result
fails with an empty log when the condition is not constant, and the
WebGL contexts of the page are lost.

## Not done

- `.length()` of an object with an effect in the size of an array, in a
  `case` label and in the initializer of a global: no statement can stand
  there. The checker accepts these and the object is not evaluated;
  Chrome 159 refuses them as not constant.
- The GLSL ES 3.00 dialect has none of this. Nobody has measured Mesa
  with these shaders; the driver test prints the differences there and
  checks only that the programs link.
- The emitter does not remove an expression without an effect that it
  writes as a statement (`a > 0;`).
