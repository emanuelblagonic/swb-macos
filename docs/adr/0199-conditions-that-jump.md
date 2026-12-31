# ADR 0199: conditions that jump

- Status: accepted
- Date: 2026-12-31
- Amends: ADR 0026 section 4 (the instructions)

## Context

A count of the executed instructions on eight large pages (a build that counts kinds and pairs; 956 million instructions in
9 seconds of each page) shows what the interpreter does on real pages. It is not what the small programs of the benchmarks do:

| Instruction | Share |
|---|---|
| `Move` | 13.7 % |
| `GetNamed` | 12.0 % |
| `Int` | 7.4 % |
| `LoadCapture` | 7.0 % |
| `JumpIfFalse`, `JumpIfTrue` | 11.4 % |
| `StrictEq`, `StrictNe` | 7.6 % |
| `Call`, `Return` | 7.3 % |
| arithmetic, all | 7 % |

7.3 % of all pairs are a `===` or `!==` and a jump that reads its Boolean, and 3.1 % are a constant (`Int`, `Null`) and such a comparison: long chains
of tests on `x.tag` and `x.$$typeof` in minified code. Only `<`, `<=`, `>` and `>=` had a jump of their own.

## Decision

1. The compiler has one function for conditions, `branch(test, when)`: it returns the jumps that are taken if the truth value of `test` is `when`. `!`,
   `&&`, `||` and `,` pass it on to their operands, so no value of the whole is made. A constant condition (`1`, `!0`) is a jump or nothing. `if`,
   the loops, `?:` and `&&`, `||` and `?:` whose value nobody reads use it.
2. New instructions: `JumpIfStrictEq` and `JumpIfStrictNe` of two registers; `JumpIfIntEq` and `JumpIfIntNe` with the integer in the instruction;
   `JumpIfNull`, `JumpIfNotNull`, `JumpIfUndefined` (`void 0`); `JumpIfEqNull` and `JumpIfNeNull` for `== null`, which also see an object with
   `[[IsHTMLDDA]]`. A `case` of a `switch` takes them too: one instruction in place of three.
3. `===` compares integers, objects, Booleans, `null` and `undefined` in the loop, without a call.
4. `LoadCallee` loads a captured function and `undefined` as its `this`, and `ReturnUndefined` returns without a register.
5. `Call` has the register of its result. Before, the result came into the register of the callee and a `Move` followed almost every call. The register is
   written when the call returns, so the callee and an exception see its old value.
6. The loop reads the operands of an instruction from the code. Before, it copied each instruction of 12 bytes to its own stack first.

## Consequences

The 41 small programs of the benchmark take 6 % less time together (geometric mean; the best of three runs each, on an Apple M1 Max). Loops
over arrays and property reads gain up to 17 %, regular expressions and the built-in functions of strings nothing. Point 6 alone changes less than the noise.
What a page gains was not measured: its times differ more from load to load.


- `x === undefined` with the identifier still loads the global: a script can declare a local with that name, and the scope analysis would have to say
  that it did not. Minified code writes `void 0`.
- A `switch` with many integer cases still tests them one after the other.
- The random conditions of `crates/js/tests/branches.rs` run as the test of each statement and as a value; results and the order of the calls must agree.
