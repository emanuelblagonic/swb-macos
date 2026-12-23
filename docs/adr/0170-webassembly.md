# ADR 0170: WebAssembly: an interpreter, and its link with the JavaScript heap

- Status: accepted (2026-12-23)
- Applies to: `crates/wasm/`, `crates/web/src/wasm/`,
  `crates/js/src/host/wasm.rs`
- Related: ADR 0003 (dependencies), ADR 0025 and 0026 (the JavaScript
  engine), ADR 0028 (the bindings)

## Context

Sites test for `WebAssembly` and refuse a browser without it (duolingo.com),
or need it: editors, maps, codecs, databases, cryptography. The ground rules
name WebAssembly as "not in scope" of the milestone for videojs.org. That line
says what that page does not need; it does not exclude the feature. This work
adds it because many pages need it.

## Decision

**1. The code is written here.** `swb-wasm` has the decoder, the validator and
the interpreter. The JavaScript engine of swb is written here too, and this
one must fit its heap (section 5). The source was the specification; no engine was read. The crate has no `unsafe`
code and depends only on `thiserror`.

**2. The version is 2.0 with three later proposals:** the vector instructions
(also the relaxed ones), tail calls, and exceptions in both forms (`try_table`
and the older `try`, which compilers still write). Not there: threads and
shared memories, the types of the garbage collection proposal, memories with
64-bit addresses, more than one memory, and the stack switching for promises.

**3. An interpreter of register code, no machine code.** Machine code needs
writable and executable memory and `unsafe` code. Instead:

- A module is validated as a whole when it is made, on up to six threads when
  the bodies have more than 512 KB (24 MB take about 24 ms). A function compiles
  to the code of the interpreter at its first call.
- One walk validates and compiles. The code has instructions of 8 bytes; their
  operands are slots of the frame, so `local.get` is no instruction, and an
  operator reads and writes locals directly. Comparisons and jumps, and constants
  and operators, are joined.
- A frame sees a window of 65,536 slots, and a register has 16 bits, so Rust
  needs no bounds check for a register. A function that needs more than 65,000
  slots is refused.
- A call uses no stack of Rust. The interpreter stops and returns to its
  driver for all that it cannot do itself: a call of a script function, the bytes
  of a memory that a script holds, a look at the clock every 500,000
  steps. An instruction is one step; one that does much work (a fill, a copy, a
  throw) counts its work and looks at the clock itself, so code without a loop
  ends too. The driver adds the steps to the time of the page. So nothing of the store is borrowed while scripts run, and
  scripts can call back into it.

**4. The interfaces are written by hand**, not made from Web IDL: the checks,
the messages and the order of the members are those of the JavaScript engine in
Chromium, not those of its bindings. `WebAssembly` is a lazy global property, so
a page that does not use it pays nothing.

**5. One collection covers both heaps.** The store names things by numbers. The
collector of the JavaScript heap marks; an object of the API marks its thing in
the store, and a thing marks the values that it holds and its object. At its
next use the store frees what was not marked. Cycles through both sides
(an instance whose import refers to its exports) are freed. The value stack has
no types, so a reference has a tag in its upper bits, and a number that looks like
one keeps a thing alive for longer, which is harmless. The host names each thing that
it made and that no object or instance has yet (`Store::hold_entity`), because every
allocation in the JavaScript heap can collect.

The bytes of a memory are one `Vec` that moves between the store and the
`ArrayBuffer` that scripts see, without a copy and without `unsafe`: to the store
when code reads the memory, back before a script runs. A write is visible on the
other side at once. A growth detaches the old buffer.

**6. Messages and behaviour are those of Chrome 159**, measured as a black box
(`crates/web/tests/web_assembly/`: about 360 expressions with their results).
The differences that remain are in the list `DEPARTURES` of
`crates/web/tests/web_assembly.rs`. Two are choices for the specification: a
`DataView` is a buffer source, and lists are iterables. `new
WebAssembly.Module()` has no limit of 8 MB in windows. As in Chrome,
`instantiate(module, imports)` reads the imports and runs the start function before it
returns its promise; the form with bytes does both in a later task.

**7. Limits.** The limits of the JavaScript API (functions, locals, sizes) are
those of the specification. In addition:

- a memory has at most 1 GiB (16,384 pages). A module can name a larger maximum;
  the growth to it fails, as when there is no memory;
- the memories, tables and instances of the top-level document use at most 2 GiB,
  and so do those of its frames together and of its workers together;
- exceptions count in the same budget with their values. The store asks for a
  collection after 8 MiB of new ones, and when the budget has no room; if that does not
  help, the code ends with a `RangeError`;
- 100,000 nested calls and one million slots; a call of a script function also
  counts in the limit of the JavaScript stack. Both give the `RangeError` of scripts;
- the validator counts its visits of values in lists (blocks, calls, catch clauses,
  tail calls) and stops inside a body, so many blocks with a thousand results are
  refused, not slow;
- the time limit of scripts and `Worker.terminate()` end WebAssembly code.

## Consequences

Release build on the development Mac under load, the best of five runs, with the
same work in swb's JavaScript:

| Work                                 | WebAssembly | JavaScript of swb |
|--------------------------------------|-------------|-------------------|
| 10,000,000 steps of an integer loop  | 58 ms       | 847 ms            |
| `fib(27)`                            | 14 ms       | 41 ms             |
| Sieve to 2,000,000                   | 51 ms       | 291 ms            |
| 1,000,000 calls from a script        | 101 ms      | 56 ms             |
| 1,000,000 calls of a script function | 117 ms      | 71 ms             |

An engine with a compiler is much faster: V8 11.3 needs a quarter of the time for
the integer loop and a tenth for `fib`. Programs that compute much (a codec, a
game) will be slow. A compiler to machine code would need its own ADR, because it
needs `unsafe` code.

The interpreter was compared with V8 11.3 on about 27,000 random modules (results,
traps, memory; no difference). The generator and the official test suite are not in
the repository.

## Alternatives

- **An existing interpreter or compiler as a dependency.** Less work and, with a
  compiler, faster code. Not taken: the core of a browser is what this project
  writes itself, and the exact messages, the collector and the driver would need
  changes in it.
- **A stack machine that reads the binary format directly.** Simple, but each
  `local.get` is a step. Not taken because of its speed.
- **A copy of the memory at each border.** Simple, but a call would cost the size
  of the memory.
