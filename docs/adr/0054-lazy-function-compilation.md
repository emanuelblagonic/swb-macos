# ADR 0054: Function bodies compile at their first call

- Status: accepted (M20 step 3b). Amends ADR 0026 sections 3 ("Lazy
  compilation"), 4 (code objects) and 8 (accounting).
- Date: 2026-12-10

## Context

ADR 0026 section 3 compiled every function when its script was compiled
and kept what a lazy compiler needs: offsets into a shared source, a
scope analysis that can run on one function, and the kept source text.
Lazy compilation was to come "only if measurements on the targets show
the need" (memo 2.3).

M20 step 1b measured the need. YouTube's watch page (target 14) loads 13
MB of script, which compiles to 73 MiB of code in the script heap; only
10,178 of its 62,370 functions ever run (17.6 MiB of code). The code of
functions that never run is a third of the heap at the limit. The owner
chose the full fix of the heap (ground rules, 2026-12-10): one key index
per key list and a larger limit (step 3a, ADR 0028 amendment of
2026-12-10), and this change.

ECMA-262 requires all early errors of a script before it runs (§16.1.5);
`Function.prototype.toString` returns the source text of a function
(§20.2.3.5); error messages and stack traces carry positions. None of
these may change. Memo 2.3 describes the technique as the literature has
it: a full parse with the early errors first, then a parse and a compile
of one function at its first call, with a stored description of the
scopes around it.

## Decision

### 1. What compiles at once and what at the first call

The compile of a script or a module keeps the full parse and the full
scope analysis of ADR 0026 (all early errors, the storage of every
binding, the capture lists). Code generation then starts at the top level
and descends: a function whose parent got code is either compiled too
(eager) or gets a stub; the functions inside a stub get nothing yet.

Compiled at once:

1. the top level of a script or a module;
2. everything in eval code, in the function of a `Function` constructor
   call and in an event handler (they are compiled from a string at run
   time and usually run at once);
3. a function that contains a direct `eval` or a function with one
   (`needs_scope_description`), and every function inside a function
   with a direct `eval` (their free names can be dynamic, ADR 0026
   "Dynamic scope");
4. a function inside a `with` body (its free names are dynamic);
5. class constructors, default constructors and the field initializer
   functions of classes (the class definition gives them their fields,
   their brand and the class's source text), and every function inside a
   derived constructor (the checked `this` and `super(...)`);
6. a function that is called where it is defined: a function expression
   or an arrow function that is the callee of a call or of `new`, also in
   parentheses or through `.call` and `.apply` (`(function () {...})()`,
   `!function () {...}()`, `(() => {...})()`), and a function expression
   that is an argument of such a call (the factory of the UMD pattern
   `!function (root, factory) {...}(this, function () {...})`, which the
   wrapper calls at once); a stub would be compiled at once anyway, after
   a second parse of its text (the module wrappers and factories of
   bundles are up to megabytes long);
7. a function with a list (call arguments, an array or object literal)
   of 16,384 or more elements, with the functions around it (the list
   belongs to the innermost function whose source range has it), and a
   function with more than 32,768 declared registers: the temporaries of
   the code generator then cannot run out in a lazy compile, so the error
   "Expression needs too many registers" keeps its time (section 5).
   (A first version made the whole compile eager; YouTube's main bundle
   has such a list, so none of its functions waited.)
8. a function whose text has 32,768 code units or more: its code is a
   small part of its text (the functions inside it get stubs), and its
   first call would parse all of the text again. Measured without this
   rule and without the factories of rule 6: the second parses of module
   factories and of the module functions of bundles made the loads of
   OpenStreetMap 21 %, GitHub 12 % and BBC 8 % slower than with every
   function at once; with both the differences are -26 % to +11 %
   (section "Consequences").

Every other function (declarations, expressions, arrow functions,
methods, getters and setters, generators and async functions) gets a stub
when its parent compiles, and its code at its first call. A runtime
option turns the stubs off (`RuntimeConfig::lazy_functions`; the shell
and the test262 runner have `--eager`), for tests and measurements.

### 2. The stub

A stub is a `FunctionCode` without instructions, constants or tables,
with what a closure needs before the first call and what the second parse
needs:

- for closures, `Function.prototype.toString` and stack traces: the
  kind, the `this` mode, the strictness, `length`, the name and the debug
  name (both atoms), the source span, the shared source, and the capture
  list (where a closure takes each cell from its parent);
- for the parse: the start and end offsets, the offset of the parameter
  list of a method (the second parse starts there, so that a computed key
  is not parsed again: it belongs to the parent's code), the form
  (declaration, expression, method, arrow) with the function kind and the
  generator and async flags, and the parser context at the function's
  start, recorded by the first parse in the function's AST record: the
  outer strictness, whether the code is module code, the `yield` and
  `await` rules of the enclosing code, whether `new.target`, `super`
  properties, `super(...)` are allowed and whether `arguments` is
  forbidden (class field initializers), and the `in` flag of an arrow in
  a `for` head;
- for the scope analysis: one entry per capture, in the order of the
  capture list: the binding's name (an atom), its kind (`let`, `const`,
  the class name, an import, `this`, `arguments`, the home object, ...),
  whether a load from the function needs the temporal dead zone check
  (computed by the first analysis with the rule of ADR 0026 section 3,
  which gives the same answer for every reference in the function and
  in the functions inside it), and for the private environment of a
  class the private names that the function uses with their index in the
  environment and their kind (field, method, accessor).

The stub and its code object are the function's code object for its
whole life: closures keep the stub's code object; the compiled code is
stored in the stub (`LazyCode::body`, set once) and traced and counted
through the code object.

### 3. The first call

`enter_function` (the one path of every closure call and construct)
finds a stub with no body and compiles it, then updates the closure to
the compiled code; a closure made later from the same constant takes the
compiled code at once. The compile:

1. takes the function's text from the kept source (`SourceText`): the
   one-width forms are sliced without a copy, the mostly-Latin-1 form
   copies the function's units only. The lexer reads the slice with a
   base offset, so every token, node and error has the offset of the
   whole script: line and column numbers, the line table, the spans and
   `Function.prototype.toString` are those of the first compile;
2. parses it (`swb_js_syntax::parse_lazy_function`) below a synthetic
   function whose scope declares one binding per capture entry, in the
   capture order, with its name and kind, and one class body scope per
   captured private environment with its private names. The parser
   context is the recorded one. The parse must end at the function's
   recorded end, or the compile is an internal error;
3. runs the scope analysis with two additions: the function's capture
   list is seeded with the synthetic bindings in the stub's order before
   any reference resolves (so capture `i` is the stub's capture `i`, and
   the closures made before the compile fit the code), and after the
   analysis each reference to a synthetic binding gets the stub's dead
   zone flag, and each synthetic private name its index;
4. compiles the function and descends into its nested functions with
   the rules of section 1 (nested stubs get their entries from the
   analysis of this parse; an entry for a synthetic binding is copied
   from the outer stub);
5. creates the code objects in a no-GC region (ADR 0026 section 3: a
   compile does not collect), gives the new nested code objects the
   script or module of the stub's code object (`[[ScriptOrModule]]`,
   ADR 0034 section 4), stores the body in the stub and charges its bytes
   to the heap.

The early errors all happened in the first parse; the second parse of the
same text in the same context finds none. The only errors a first call
can now raise are those of resources:

- the heap: the parse tree and the compile data count against the limit
  while they exist (ADR 0026 section 3); the lazy compile checks the room
  without collecting (the callers of a call do not expect a collection
  inside it) and ends the script with the heap-limit termination if
  there is none. The interpreter's safepoint before every call collects
  first when a collection is due, so this needs a heap within the size of
  one function's tree of its limit;
- the recursion budget: the second parse and the compile charge the
  shared budget from the depth of the call (native re-entries charge it
  too). A function that the first parse accepted near the nesting limit
  can then fail with `RangeError` "Maximum call stack size exceeded" at
  the call, as a stack overflow in Chromium does;
- time: the parse charges the time countdown per code unit, as eval code
  does.

A compile is not re-entrant: it runs no script code. A function compiled
during a stress run (`--stress`) gets its collection at the next
safepoint, with the body reachable through the closure's code object.
Generators and async functions compile at the call that creates the
generator or starts the function; methods, getters and setters at their
first call through any path (property instructions, `call`, `apply`,
`Reflect`, native loops, promise jobs): all of them end in
`enter_function`.

### 4. Heap accounting

The stub's code object counts its record, its capture list and its
entries; after the first call it also counts the body (instructions,
constants, tables), charged at once. The code of a function that never
runs is no longer in the heap. The source text stays as before (the
backlog item of M20 step 1 about uncharged source text is unchanged).

### 5. Deviations and limits

- swb's own code-generator limits (the 65,535 registers of a function)
  could now fail at the first call instead of at the script's compile;
  rule 7 of section 1 keeps them at the compile for every input that
  can reach them, except a function whose expressions nest deeper than
  the recursion budget allows in a compile anyway.
- `swb-js --disassemble`, `Runtime::disassemble` and `bench-compile`
  compile eagerly (they show or measure all code).

## Consequences

- The YouTube page's code shrinks to the stubs of the functions whose
  parents ran and the code of the functions that ran; the load parses the
  text of the functions that run twice. Measured (M20 step 3b, one binary
  with and without stubs): the page's compiled code at its level is 37.9
  MiB instead of 79.5 MiB (36,494 stubs never called, 15.7 MiB), its live
  data 216 MiB instead of 263 MiB, and its load 1.35 s instead of 1.54 s.
  The heap that the limit counts includes the free slots inside the
  arenas, about 100 MiB after the app's render burst, so it fell less.
  The loads of the other JavaScript targets change by -26 % to +11 %
  (details in `docs/milestone-records.md`, M20 "Step 3b
  results"); a script whose functions
  all run once is slower (every function is parsed twice).
- Every call of a closure tests one field of its code (`lazy`); the
  compiled code replaces the stub in the closure at the first call.
- The parser records a small context per function, and the lexer reads a
  slice with a base offset; both are used only by the lazy parse.
- Tests: the code of compiled stubs equals the code of a compile at once,
  function by function, in unit tests and on every script of the
  JavaScript fixtures (`bench-compile --check-lazy`); the behaviour with
  and without stubs, with and without the stress mode, each risk of
  section 3 with a function that runs later, from another closure, after
  a collection (`crates/js/tests/lazy_functions.rs`); test262 with stubs
  and its stress mode.
