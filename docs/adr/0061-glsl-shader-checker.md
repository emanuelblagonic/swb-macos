# ADR 0061: The GLSL ES 3.00 shader checker

- Status: accepted (M23 step 3). Amended by M23 step 4 (sections 9 to 11).
- Date: 2026-12-21
- Records the owner's decision of 2026-12-16 (`docs/ground-rules.md`): swb
  writes its own shader checker; no `mozangle`, no code from Chromium or
  ANGLE. Every shader of a page goes through the checker before the
  driver sees it (works item 4 of M23). The owner decided on 2026-12-21
  that GLSL ES 1.00 shaders and uniform blocks are not in M23 (section 1).
  The WebGL architecture is ADR 0060.

## Context

A WebGL implementation must accept only shaders that the OpenGL ES Shading
Language allows, with the WebGL restrictions (WebGL 1 §4.3 and §6, WebGL 2
§5.3 and §6), must give the same compile and link results on every
driver, and must not let a shader read or write outside its data (WebGL 1
§4.5). Drivers differ in all three. The page sees the compile status, the
info log, the link status and the reflection (active attributes and
uniforms, locations).

The voxel page has two programs (a main pass and a shadow depth pass)
with `layout(location)`, `in`/`out`, `discard`, `sampler2DArray`,
`sampler2DShadow`, `int` and `bool` uniforms. The Khronos WebGL
conformance suite (commit 39443210, MIT license) has 60 pages in
`conformance2/glsl3`, about 210 cases; only 56 are static compile and
link cases (survey of M23 step 1, `out/webgl-cts/survey.md`).

Chromium 148 was measured for this ADR with `tools/probes/webgl-design.json`
(cases `compile`, `link`, `reflection`, `errors`; `--webgl swiftshader` and
`--webgl llvmpipe`; the two agree except where noted):

- **Log form.** One line per diagnostic, `ERROR: 0:LINE: 'TOKEN' : MESSAGE`
  or `WARNING: 0:LINE: 'TOKEN' : MESSAGE`, each ended by a newline; the
  whole log ends with a NUL character (`\u0000`). A successful compile
  without warnings gives "". All errors are listed, in source order:
  "ERROR: 0:5: 'x' : undeclared identifier" then "ERROR: 0:6: '=' : cannot
  convert from 'const int' to 'mediump float'".
- A missing `;` at the end of line 3 is reported at the next token, line
  4: `'void' : syntax error`. An empty source and a source of only
  `#version 300 es` give `ERROR: 1:1: '' : syntax error`. A missing `main`
  is a compile error, `ERROR: -1:-1: '' : Missing main()`.
- `#line 100` numbers the next line 100. Line continuation works.
- `#extension GL_SWB_nothing : enable` compiles with `WARNING: 0:2:
  'GL_SWB_nothing' : extension is not supported`; `: require` fails with
  the same text as an error; `#extension all : enable` fails ("extension
  cannot have 'enable' behavior"). An unknown `#pragma` compiles with
  `WARNING: ... 'swb_whatever' : unrecognized pragma`. `#error swb says no`
  gives `ERROR: 0:4: '' :  swb says no`.
- Declared names `webgl_x`, `_webgl_x`, `gl_x` fail ("reserved built-in
  name", the token is the prefix); `a__b` fails ("identifiers containing
  two consecutive underscores (__) are reserved as possible future
  keywords"). An identifier of 1024 characters compiles, one of 1025
  fails; a number token of 1025 characters fails.
- A shader without `#version` (GLSL ES 1.00) compiles in a WebGL 2
  context. `#version 310 es` fails ("unsupported shader version").
- **`#version` position** (case `version-position`, both renderers agree).
  Accepted: `#version 300 es` as the first thing of line 1, after spaces
  (`  #version 300 es`) or after a block comment that ends on line 1
  (`/* c */ #version 300 es`), and followed by a line comment. Not
  accepted: a blank first line, a line comment on line 1, a block comment
  that ends on line 2 (also when `#version` follows it on line 2). Each
  gives `ERROR: 0:N: '\n' : #version directive must occur on the first line
  of the shader` with N the line of the directive (2 after one blank line
  or a comment line, 3 after two), and then the shader counts as GLSL ES
  1.00, so more errors follow (`'out' : storage qualifier supported in GLSL
  ES 3.00 and above only`, at the first `out`). A `#version` after code
  (`precision mediump float;` on line 1) gives `ERROR: 0:2: 'version' :
  #version directive must occur before anything else, except for comments
  and white space`. GLSL ES 3.00 §3.4 is stricter than the accepted cases:
  the directive is "present in the first line", its grammar has only white
  space before it, and it is processed "before all other preprocessing,
  including line concatenation and comment processing", so it allows no
  comment before it at all; Chromium accepts a block comment on the same
  line. A blank line before `#version` is not allowed by either.
- **Macro names with `__`** (case `macro-underscores`, both renderers):
  `#define a__b 1`, `#define __x 1`, `#define x__ 1` and the function-like
  form compile with `WARNING: 0:4: 'a__b' : macro name with a double
  underscore is reserved - unintented behavior is possible` (Chromium's
  spelling); `#define _x 1` compiles without a log; `#define GL_X 1` is an
  error (`'GL_X' : macro name is reserved`). GLSL ES 3.00 §3.5 says the
  same: a macro name with two underscores is reserved "by convention",
  defining one "does not itself result in an error", and a `GL_` prefix
  "results in a compile-time error".
- A non-ASCII character in a comment compiles; outside a comment it fails
  (`'?' : syntax error`). A `#line 42 "foo.glsl"` inside a false `#ifdef`
  compiles. `#define D defined(X)` used in `#if D` fails.
- A struct nested 5 deep fails ("exceeds maximum allowed nesting level of
  4"); `?:` on arrays fails; a constant array index past the end fails; a
  fragment shader without a default float precision fails on each
  declaration; `while` loops compile; an unused local compiles without a
  warning; `#define A B` with `#define B A` compiles.
- `textureOffset` with offset 8 fails on SwiftShader and compiles on
  llvmpipe: Chromium checks the offset against the driver's
  `MAX_PROGRAM_TEXEL_OFFSET` (7 and 31).
- **Link.** Logs are plain sentences: "Types of varying 'v' differ between
  VERTEX and FRAGMENT shaders.", "FRAGMENT varying v does not match any
  VERTEX varying", "Types of uniform 'u' differ between VERTEX and FRAGMENT
  shaders.", "Precisions of uniform 'u' differ between VERTEX and FRAGMENT
  shaders.", "Attribute 'b' aliases attribute 'a' at location 1",
  "Fragment shader is not compiled.", "Fragment shader version does not
  match other shader versions.", each line ended by a newline and the log
  by a NUL. A fragment input without a vertex output links when the
  fragment shader does not use it; a vertex output that the fragment
  shader does not declare links; `invariant` on the vertex output only
  links; a vertex input and a fragment uniform of the same name link. Two
  vertex inputs with the same `layout(location)` fail even when one is
  unused; so do two names bound to one location with
  `bindAttribLocation`. Two fragment outputs with one location fail at
  compile.
- **Reflection.** A uniform that is declared and not used is not active
  (`getUniformLocation` is `null`); so is a uniform and an attribute used
  only inside `if (false)`. An active array is listed once as `name[0]`
  with its declared size (`arr[0]` size 3 although only `arr[1]` is used;
  `partial[0]` size 4); `getUniformLocation` of `name` and `name[0]` gives
  a location; of `arr[2]` gives one on SwiftShader and `null` on llvmpipe
  (the driver's own pruning shows through); past the end `null`. Struct
  uniforms are listed by field: `st.f`, `st.g[0]` (size 2). Attribute
  locations: `pos` 0 and the `mat2` `m` 3, with two unused inputs declared
  between them: the locations follow the declaration order of all
  declared inputs, the active and the unused. The active uniforms are
  listed in the order `st.f`, `st.g[0]`, `mvp`, `arr[0]`, `partial[0]`,
  `flag`, `mode`, `tex` (neither declaration nor name order).
- `getError` stays `NO_ERROR` after a failed compile or link. On a program
  that failed to link, `useProgram` and `getUniformLocation` give
  `INVALID_OPERATION`, `getActiveUniform` `INVALID_VALUE`.

Specifications: GLSL ES 3.00 revision 6
(<https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>;
below "GLSL §N"), OpenGL ES 3.0.6
(<https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>),
WebGL 1.0 (<https://registry.khronos.org/webgl/specs/latest/1.0/>) and 2.0
(<https://registry.khronos.org/webgl/specs/latest/2.0/>).

## Decision

### 1. Scope and place

- **GLSL ES 3.00** (`#version 300 es` on the first line) for WebGL 2, the
  whole language of GLSL §1 to §11, with the WebGL rules of section 3,
  except uniform blocks.
- **Uniform blocks** (`uniform Name { ... };`) are not in M23 (owner,
  2026-12-21), as uniform buffer objects (ADR 0060 section 10): a compile
  error "uniform blocks are not supported by swb" and a `warn!`.
- **GLSL ES 1.00** (no `#version`, or `#version 100`) is not in M23
  (owner, 2026-12-21). The page sees a failed compile with the log
  `ERROR: 0:1: '' : swb supports only GLSL ES 3.00 shaders (#version 300
  es)` and swb logs a `warn!` once per page. Chromium compiles them
  (measured). Backlog, with WebGL 1.
- **The crate** `swb-glsl` (`crates/glsl`): no `unsafe`, no dependencies
  (no `log` either: warnings are part of the result; the caller logs).
  Plain functions: `compile(stage, source, &Limits) -> Shader` and
  `link(&Shader, &Shader, &Bindings, &Limits) -> Program`.
- **Where it runs:** in the browser process, on the page's thread, in
  `compileShader` and `linkProgram` (ADR 0060 section 3). Only its output
  goes to the GPU process; the page's source never does.

### 2. Front end

The phases follow GLSL §3.1. Each phase is linear in its input; the limits
below make the work and the memory of every phase bounded before it
starts.

**Order of work: the first error in source order.** Chromium lists the
errors in source order and the conformance score checks the line of the
first one (section 6), so the checker must find the earliest error first.
The phases are not run one after the other over the whole source. The
preprocessor gives tokens to the parser on demand: it reads and expands
the source only as far as the parser asks (one token of look-ahead), and
it carries out a directive when it reaches it. The semantic checks run as
the parser completes each unit: each expression node when the parser builds
it, then the declaration, the statement and the function (types,
conversions, scopes, qualifiers and their order, precision, constant
folding, the rules of the statement, the calls of functions that are
already declared). The first error of any phase stops the compile. So an
error in a directive on line 5 comes before a syntax error on line 9, and a
type error in line 7 before both.

Some errors can be found only after the parse, because they need the whole
shader. They come last: if an earlier error exists, they are never
reported. They are: a missing `main` (reported as `-1:-1`, measured); a
function that is called and declared but has no definition (not measured:
reported at the line of the first call); recursion through several
functions (the call graph is complete only at the end; direct recursion is
reported at the call as soon as it is parsed); and the counting of the end
of this section (reported at the line of the declaration that makes the
count exceed its limit, found by a pass after the parse). The conformance
score (section 7) shows any case in which this order differs from
Chromium's first error; such a case goes to the backlog with its line.

**Limits** (each gives a compile error with a log line that names it; no
panic and no stack overflow at any input):

| What | Limit | Why |
|---|---|---|
| Source length | 1,048,576 UTF-16 code units | `shaderSource` takes any string; real shaders are under 200 KB |
| Preprocessing tokens after macro expansion | 1,048,576 | bounds a macro bomb (`#define A B B`, `#define B C C`, ...) at the first token past it |
| Nested macro expansions in progress | 256 | |
| Macro definitions | 65,536; parameters 256 per macro | |
| Nested `#if` groups | 256 | |
| Nesting of the parser (parentheses, blocks, statements, calls, operators) | 256 levels, one counter for all | the parser and every later pass recurse at most this deep; a test runs the deepest case on a 2 MiB stack, a quarter of the GUI main thread's 8 MiB |
| Token length | 1,024 characters (WebGL 2 §5.3.1, GLSL §3.9; measured) | |
| Macro name length | 1,024 (GLSL §3.5) | |
| Struct nesting | 4 levels (WebGL 1 §6.22; measured) | |
| Array size | at most 65,536 elements per array; the private variables (globals and locals that are not inputs, outputs or uniforms) at most 1,048,576 components in a shader | a driver compiles a huge local array slowly or not at all; not measured in Chromium |
| Functions | 4,096 per shader; the call graph is checked for recursion without recursion of the checker | |

The parse tree is kept in an arena (`Vec` of nodes with index links), so
dropping it is not recursive.

**Source and characters** (GLSL §3.1 to §3.3, WebGL 1 §6.21). The source
is the page's string. Lines end at CR, LF, CR LF or LF CR (one line each);
a backslash before a newline joins the lines (the line count goes on).
Comments become one space and may hold any character. After preprocessing
only the GLSL character set may remain (GLSL §3.2); other characters,
also inside an `#if 0` group, are allowed only where the preprocessor
skips them (WebGL 1 §6.21). A character outside the set gives `'?' :
syntax error` at its line, as Chromium. The emitted source (section 5) is
ASCII.

**Version** (GLSL §3.4). The first token of the source must be `#version
300 es`, and it must start on line 1 of the source: only white space
(spaces and tabs) and block comments that end on line 1 may come before it
(Chromium, measured; GLSL §3.4 allows no comment, so this is a departure
to the permissive side, for the one case that Chromium accepts). A blank
line, a line comment, or a comment that ends on a later line before it is
an error `#version directive must occur on the first line of the shader`
at the line of the directive; a `#version` after any other token is an
error `'version' : #version directive must occur before anything else,
except for comments and white space`. A comment after the number on the
same line is fine. Another number is an error with Chromium's messages
(`unsupported shader version`). Chromium goes on as GLSL ES 1.00 after the
position error and lists more errors; swb stops at the first, which has the
same line.

**Preprocessor** (GLSL §3.5, C++ rules where GLSL refers to them):

- Directives `#`, `#define`, `#undef`, `#if`, `#ifdef`, `#ifndef`,
  `#else`, `#elif`, `#endif`, `#error`, `#pragma`, `#extension`, `#line`;
  any other is an error. `#` may follow only spaces and tabs on its line.
- Object-like and function-like macros, no `#` and `##` operators.
  Rescanning with the C++ rule that a macro name is not expanded again
  inside its own expansion (so `#define A B` with `#define B A` ends).
- Predefined `__LINE__`, `__FILE__` (the source string number: 0),
  `__VERSION__` (300), `GL_ES` (1). Defining or undefining a predefined
  macro, or a name that starts with `GL_`, is an error; `defined` as a
  macro name is an error (WebGL 1 §6.34). A macro name that contains `__`
  is a warning, not an error: `macro name with a double underscore is
  reserved - unintented behavior is possible` at the line of the
  `#define` (GLSL §3.5; Chromium's text, measured). `#undef` of a name
  that is not defined is silent.
- `#if` and `#elif` expressions: integer pp-constant-expressions with the
  operators of GLSL §3.5 in 32-bit arithmetic, `&&` and `||`
  short-circuit, an undefined identifier that is evaluated is an error,
  `defined` produced by a macro expansion inside the expression is an
  error (WebGL 1 §6.34; measured). Division by zero in an evaluated
  operand is an error.
- `#line N` and `#line N S`: the next line is N (GLSL 3.00 semantics;
  measured), the source string is S.
- `#pragma`: `STDGL ...` is reserved and ignored; `optimize(on|off)` and
  `debug(on|off)` are accepted and ignored; `STDGL invariant(all)` makes
  all outputs of a vertex shader invariant (GLSL §4.6.1); anything else is
  a warning "unrecognized pragma" (as Chromium). Tokens after `#pragma`
  are not macro-expanded.
- `#extension`: swb supports no extension, so `NAME : require` is an
  error and `NAME : enable`, `warn` or `disable` a warning "extension is
  not supported"; `all : require` and `all : enable` are errors ("extension
  cannot have 'require' / 'enable' behavior"), `all : warn` and `all :
  disable` are accepted. A directive after the first token that is not a
  preprocessor token is an error (WebGL 2 §6.24). No macro expansion on
  `#extension` and `#version` lines.
- `#error`: an error whose message is the rest of the line.

**Tokens** (GLSL §3.6 to §3.9): keywords; the reserved words of GLSL §3.8
are errors; identifiers; decimal, octal and hexadecimal integer constants
with the `u` suffix (a value that does not fit 32 bits is an error, GLSL
§4.1.3); floating constants with the `f` suffix; operators. Identifiers
are checked when they are declared: `gl_` (GLSL §3.9), `webgl_` and
`_webgl_` (WebGL 2 §5.3) and any name with `__` (Chromium, measured; GLSL
§3.8 only reserves them, and WebGL 1 §6.44 asks to support them in WebGL
1, so this follows Chromium's verdicts for WebGL 2) are errors.

**Parser.** Hand-written recursive descent for the grammar of GLSL §9,
with precedence climbing for expressions. The grammar's ambiguities
(constructors and declarations that start with a type name, a struct
definition in a declaration) are resolved by the symbol table: the parser
asks the scope whether an identifier names a type. Rejected: a generated
parser (a dependency or a generator for one grammar; no control of the
error position and of the nesting bound).

**Semantic rules** (GLSL §4 to §8; the error list of GLSL §10):

- Types: scalars, vectors, matrices, `void`, the 15 sampler types of GLSL
  §4.1.7, structs, one-dimensional arrays (sized, or sized by the
  initializer), array constructors and `length()`. Implicit conversions do
  not exist (GLSL §4.1.10).
- Scopes and names (GLSL §4.2): one name space per scope for variables,
  functions and types; built-in functions may be overloaded only by
  hiding (GLSL §4.2.3, §6.1); a function declaration before use;
  prototypes match their definition (return type, qualifiers).
- Storage qualifiers (GLSL §4.3): `const` with an initializer that is a
  constant expression; `in` and `out` at global scope only; `uniform`;
  the types that GLSL §4.3.4 and §4.3.6 allow for each interface (vertex
  inputs: no `bool`, opaque types, arrays or structs; vertex outputs and
  fragment inputs: no `bool`, opaque types, arrays of arrays or of
  structs, structs that hold arrays or structs, and integer types need
  `flat`; fragment outputs: no `bool`, opaque types, matrices or structs,
  `layout(location)` on each when there is more than one, no location
  used twice (measured as a compile error), arrays only indexed by
  constant integral expressions).
- `layout` (GLSL §4.3.8): `location` on vertex inputs and fragment
  outputs only; uniform block layouts (section 1).
- Interpolation (`smooth`, `flat`, `centroid`) and their order (GLSL
  §4.7).
- Precision (GLSL §4.5): the defaults of GLSL §4.5.4 (vertex shader: float
  and int `highp`, `sampler2D` and `samplerCube` `lowp`; fragment shader:
  int `mediump`, `sampler2D` and `samplerCube` `lowp`, no default for
  float); the other sampler types have no default in either stage. A
  declaration or an expression without a precision where none is defined
  is an error (measured: one error per such declaration). Each
  expression gets its precision by GLSL §4.5.2.
- Constant expressions (GLSL §4.3.3) are folded: 32-bit integer arithmetic
  that wraps, single-precision float arithmetic, the built-in functions
  that GLSL allows in constant expressions. Folding gives array sizes,
  constant indices, `case` labels, texel offsets and the conditions that
  reflection prunes (section 4).
- `invariant` (GLSL §4.6.1): only on outputs, as a qualifier or as a
  redeclaration at global scope before use.
- Statements (GLSL §6): `for`, `while`, `do` without the GLSL ES 1.00
  restrictions; `switch` with constant integer `case` labels, no
  duplicates, no statement before the first label, a label followed by a
  statement; `break` and `continue` only where they belong; `discard` only
  in fragment shaders; `return` with the right type and value; a
  function with a result whose end can be reached without a `return` is
  not an error (GLSL §6.1 leaves the value undefined; the emitter adds a
  `return` of zero at the end, section 5; not measured in Chromium); no
  recursion, also not through several functions (GLSL §10 S0053).
- Expressions (GLSL §5): operators and their operand types; swizzles
  (no mixed sets, no repeated components on the left side of an
  assignment); l-values; `?:` and `,` not on `void`, arrays or structs
  that hold arrays (WebGL 2 §6.26); arrays of samplers only indexed by
  constant integral expressions (GLSL §12.30); a constant index of an
  array, vector or matrix inside its size (S0020, S0021).
- Built-in variables and constants (GLSL §7): `gl_VertexID`,
  `gl_InstanceID`, `gl_Position`, `gl_PointSize`, `gl_FragCoord`,
  `gl_FrontFacing`, `gl_PointCoord`, `gl_FragDepth`, `gl_DepthRange`; the
  constants of GLSL §7.3 from swb's limits (ADR 0060 section 6).
- Built-in functions (GLSL §8): all of them, with every overload; a table
  in Rust written from the specification's lists. The texture functions
  with offsets check the offset against `MIN_PROGRAM_TEXEL_OFFSET` and
  `MAX_PROGRAM_TEXEL_OFFSET` of swb's limits (-8 and 7; WebGL 2 §6.11),
  so the verdict is the same on every driver.
- `main`: exactly one, `void main()`; missing is a compile error
  (measured: `ERROR: -1:-1: '' : Missing main()`).
- Counting (GLSL §11): vertex outputs and fragment inputs that are
  statically used, by the packing algorithm of GLSL §11 with
  `MAX_VERTEX_OUTPUT_COMPONENTS / 4` and `MAX_FRAGMENT_INPUT_COMPONENTS /
  4` rows (built-in inputs counted as GLSL §11 says); uniforms of each
  stage by the same algorithm with `MAX_VERTEX_UNIFORM_VECTORS` and
  `MAX_FRAGMENT_UNIFORM_VECTORS` rows (GLSL ES 3.00 has no algorithm for
  uniforms; WebGL 1 §6.26 uses this one); samplers against the texture
  image unit limits; vertex inputs (matrix columns count) against
  `MAX_VERTEX_ATTRIBS`. A failure is a compile error, or a link error for
  what needs both stages.

### 3. The WebGL rules on top of GLSL ES

From WebGL 1 §4.3 and §6 and WebGL 2 §5.3 and §6, the rules that concern
shaders:

| Rule | Source | swb |
|---|---|---|
| Only GLSL ES (no desktop GLSL functions or variables) | WebGL 2 §5.3 | the checker knows only GLSL ES 3.00 names |
| `webgl_` and `_webgl_` reserved | WebGL 1 §4.3, WebGL 2 §5.3 | error when declared (functions, variables, struct names and fields) |
| Tokens and identifiers up to 1024 characters | WebGL 2 §5.3.1 | error past it |
| Names in `bindAttribLocation`, `getAttribLocation`, `getUniformLocation` up to 1024 characters and in the character set | WebGL 2 §5.3.2, WebGL 1 §6.21 | `INVALID_VALUE` (API, ADR 0060) |
| Characters outside the set allowed in comments and skipped groups | WebGL 1 §6.21 | section 2 |
| Struct nesting at most 4 | WebGL 1 §6.22 | error |
| `defined` from a macro in `#if` is an error; `defined` as a macro name is an error | WebGL 1 §6.34 | error |
| `#extension` before the first non-preprocessor token | WebGL 2 §6.24 | error |
| `?:` and `,` not on void, arrays, structs with arrays | WebGL 2 §6.26 | error |
| Texel offsets in range | WebGL 2 §6.11 | error, with swb's limits |
| Uniform block layouts only `std140` | WebGL 2 §6.25 | moot in M23 (no uniform blocks) |
| Vertex attribute aliasing is an error | WebGL 2 §6.17, GLSL §12.46 | link error, from the declarations (measured: also unused inputs) |
| Variables and outputs start at zero; `gl_Position` (0, 0, 0, 0); a statically assigned `gl_FragDepth` 0 where not assigned | WebGL 1 §6.32, §6.39; WebGL 2 §6.4, §6.33 | the output does it (section 5) |
| No reads or writes outside an array, vector or matrix | WebGL 1 §4.5 | constant indices: error; dynamic indices: clamped (section 5) |
| Texel fetches outside the texture give 0 | WebGL 2 §6.12 | the output does it (section 5) |
| Packing of uniforms and varyings | WebGL 1 §6.26 | section 2, Counting |
| `__` in identifiers | WebGL 1 §6.44 (WebGL 1); Chromium rejects in WebGL 2 | error, as Chromium |

WebGL 1 §6.33 (global initializers that are not constant) and §6.35
(`#extension` anywhere) apply to GLSL ES 1.00 only and are not in M23.

### 4. Reflection and link

**Static use and activity.** A variable is statically used (GLSL §3.10.1)
if a statement reads or writes it in `main` or in a function that `main`
calls directly or through others. Branches of an `if` whose condition is
a constant expression are pruned first: the branch that cannot run does
not count (Chromium, measured with `if (false)`). Nothing else is pruned
(no `?:`, `&&`, `||` or loop analysis). Active attributes, uniforms,
vertex outputs, fragment inputs and outputs are the statically used ones.
OpenGL ES 3.0.6 §2.12.5 and §2.12.6 leave "active" to the driver; swb's
rule is deterministic and close to Chromium's measured answers, and the
driver never decides it, because the GPU process maps only the names that
the checker reports (ADR 0060 section 3).

**What reflection lists** (`getActiveAttrib`, `getActiveUniform`,
`getProgramParameter(ACTIVE_*)`): one entry per active leaf variable;
arrays as `name[0]` with their declared size; struct members by field
path (`st.f`, `st.g[0]`); the type enum and the size. Order: the vertex
shader's uniforms in declaration order, then the fragment shader's that
the vertex shader does not declare, in declaration order. Departure:
Chromium's order is neither (measured); OpenGL ES does not define one.
`getUniformLocation` accepts `name`, `name[0]` and `name[i]` for every `i`
below the declared size of an active array, and the field paths of
structs; anything else is `null` (as Chromium on SwiftShader).

**Attribute locations** (decided at link, in this order): names bound
with `bindAttribLocation` before the link; `layout(location)` in the
shader (an error if it contradicts a binding of the same name, OpenGL ES
3.0.6 §2.12.5); then every other declared vertex input, active or not, in
declaration order, at the lowest free locations (a matrix takes one per
column). This gives Chromium's measured locations (`pos` 0, `m` 3).

**Link** (GLSL §4.3.10, §10.4; OpenGL ES 3.0.6 §2.12.3), in the browser,
with Chromium's log sentences where measured:

- Both shaders compiled ("Vertex shader is not compiled." / "Fragment
  shader is not compiled."), the same version ("Fragment shader version
  does not match other shader versions.").
- Each statically used fragment input has a vertex output of the same name
  ("FRAGMENT varying NAME does not match any VERTEX varying"); declared
  pairs have the same type and array size ("Types of varying 'NAME' differ
  between VERTEX and FRAGMENT shaders.") and the same interpolation
  qualifier (GLSL §4.3.9); precision and `invariant` may differ (GLSL
  rev. 6; measured).
- Uniforms declared in both stages have the same type, precision, array
  size and struct definitions, names and fields included ("Types of
  uniform ..." / "Precisions of uniform ..."; GLSL §10.4 L0001).
- Vertex inputs: no two declared inputs at one location ("Attribute 'B'
  aliases attribute 'A' at location N"), locations below
  `MAX_VERTEX_ATTRIBS`, the active inputs within the limit.
- The counts of section 2 that need both stages.
- A vertex input and a fragment uniform may share a name (GLSL §12.47;
  measured).

The result holds the reflection, the attribute locations, and the map
from each active name of the page to the emitted name (section 5) that
the GPU process uses.

### 5. The output to the driver

The checker emits new GLSL ES 3.00 text from the checked tree; the page's
source never reaches the driver.

- **Header:** `#version 300 es`, then the precision statements of the
  tree; no other directive. Macros are expanded; `#line`, `#pragma` and
  `#extension` are gone. Each declaration carries its precision
  explicitly, so the driver's defaults do not matter.
- **Names.** Every user name is renamed. Names that must match between
  the stages or that the GPU process looks up (uniforms, vertex outputs
  and fragment inputs, and the struct types and fields that they use)
  become `_u` + the page's name when it has at most 1,000 characters, else
  `_h` + 16 hex digits of a 64-bit FNV-1a hash of the name; the link step
  checks that no two names of one program map to the same emitted name
  (an error "swb: name collision", never seen in practice). Vertex inputs
  and fragment outputs become `_a0`, `_a1`, ... and `_o0`, ... with
  explicit `layout(location = N)`. Locals, functions and other types
  become `_lN`, `_fN`, `_tN`. Reasons: driver compilers parse newer
  GLSL versions and may reserve words that GLSL ES 3.00 allows
  (`buffer`, `shared`, `precise`); `__` and long names reach no driver;
  the emitted text is the same for the same tree.
- **Defensive transforms:**
  - Every dynamic index of an array, a vector or a matrix is clamped:
    `a[clamp(i, 0, N - 1)]` for `int`, `a[min(i, N - 1u)]` for `uint`; the
    index expression is evaluated once, as in the source. Robust buffer
    access does not cover arrays inside a shader (WebGL 1 §4.5).
  - A function with a result ends with a `return` of zero, for the paths
    that reach its end without one.
  - Locals and globals without an initializer get zero; `main` starts by
    setting user outputs to zero, `gl_Position` to (0, 0, 0, 0), and, if
    the shader assigns `gl_FragDepth` anywhere, `gl_FragDepth` to 0
    (section 3).
  - `texelFetch` and `texelFetchOffset` go through a helper per sampler
    type that returns 0 for coordinates or a level outside the texture
    (`textureSize`), WebGL 2 §6.12.
  - Not done: loop limits (they change the program and cost time; the
    watchdog of ADR 0060 section 5 handles a shader that does not end),
    checks of integer division by zero (an undefined value, not undefined
    behaviour, GLSL §1.3), a rewrite of `?:` or of short-circuit
    operators (the GLSL 4.10 dialect of macOS has one, for expressions
    with effects: ADR 0185).
- **Line numbers.** The emitted text has its own lines. Driver logs never
  reach the page (ADR 0060 section 3); the `warn!` of a driver failure
  shows the emitted text with its line numbers.
- **Maps.** The result has, for each interface variable: the page's name,
  the emitted name, type, precision, array size, static use and location.
  The browser keeps it with the shader and the program; the GPU process
  gets the emitted names of the active uniform elements in the order of
  the reflection, resolves their locations once after its link, and the
  `uniform*` commands carry the reflection index (ADR 0060 section 3).

### 6. Compile status and log

- `getShaderParameter(COMPILE_STATUS)` is the checker's verdict; it is
  `false` before the first compile. `getShaderInfoLog` is "" before a
  compile and after a compile without diagnostics. `getError` is not
  changed by a failed compile or link (measured).
- **Log form:** Chromium's (measured): one line per diagnostic,
  `ERROR: 0:LINE: 'TOKEN' : MESSAGE` and `WARNING: 0:LINE: 'TOKEN' :
  MESSAGE`, each ended by `\n`, and a NUL character at the end of a log
  that is not empty. LINE follows `#line`. The source string number is 0
  (WebGL has one string per shader). A failure that has no place uses
  Chromium's forms: `1:1` for an empty source, `-1:-1` for a missing
  `main`.
- **Which diagnostics:** the warnings in source order up to the first
  error, then the first error; the checker stops at the first error. The
  first error is the earliest in source order, by the order of work of
  section 2 (errors that need the whole shader come last). Departure:
  Chromium lists all errors (measured); the first one is the one that a
  page or a developer reads, and recovery after an error is where
  compilers differ most.
- **Messages:** swb's own English text. Where the conformance records
  (section 7) or the probe show Chromium's text for an error, swb uses
  the same text, so that the most common errors read the same.
- **Link log:** the sentences of section 4, each ended by `\n`, the log
  ended by a NUL.
- **The rule that the conformance score checks:** the compile status, the
  link status, and for a failed compile the LINE of the first `ERROR:`
  line, must equal Chromium's. The token and the message are not scored.

### 7. Conformance

- **Recording.** Step 4 adds a tool command (`swbtools webgl-cts record`)
  that clones the Khronos WebGL repository at commit 39443210 into
  `out/webgl-cts/` (as `just test262` does) and runs the 60 pages of
  `sdk/tests/conformance2/glsl3` in Chromium headless, `--webgl
  swiftshader` (Chromium's default renderer) and again `--webgl llvmpipe`,
  each page served by the local case server, with an init script that
  wraps `shaderSource`, `compileShader`, `getShaderParameter`,
  `getShaderInfoLog`, `bindAttribLocation`, `attachShader`, `linkProgram`,
  `getProgramParameter` and `getProgramInfoLog`. It keeps each compile
  (stage, source, status, log) and each link (the two compiles, the
  bindings, status, log) that Chromium does, the generated cases
  included, without duplicates.
- **Storage:** `crates/glsl/tests/data/khronos-glsl3.json` (compact JSON),
  with the commit, the page of each case, and the notice: the sources are
  test shaders of the Khronos conformance suite under the MIT license
  (survey, step 1); the license text is in
  `crates/glsl/tests/data/KHRONOS-WEBGL-LICENSE.txt` and a line in
  `THIRD_PARTY_NOTICES.md` and `docs/credits.md`. A case whose verdict
  differs between the two renderers is marked; its expected verdict is
  the one that swb's limits give (for example a texel offset of 8 fails,
  as on SwiftShader).
- **The starting subset:** every recorded GLSL ES 3.00 compile and link
  (the static cases of the survey and the generated ones). The GLSL ES
  1.00 compiles of the pages (default shaders of the harness) are
  counted apart and expected to fail (section 1).
- **Score:** three counts: compile statuses equal to Chromium's, first
  error lines equal for failed compiles, link statuses equal.
  `crates/glsl/tests/data/khronos-glsl3-scores.json` holds them; the test
  `conformance.rs` of `swb-glsl` (in `just check`: it needs no browser and
  no driver) fails when a count drops, and prints when one rises; `just
  glsl-scores --update` writes the new counts, as for test262.
- **The driver test** (in `just check-webgl`, ADR 0060 section 11): every
  recorded shader and program that the checker accepts is emitted,
  compiled and linked by llvmpipe in the GPU process; all must succeed.

### 8. Tests

- **Unit tests per phase:** characters and lines (CR, LF, CR LF, LF CR,
  continuations, comments with any character), every directive and its
  errors, macro expansion (function-like, nested, self-reference, the
  `defined` rules), `#if` arithmetic, tokens (every keyword, every
  reserved word, number forms and overflow), the parser (each grammar
  rule, error positions), types and conversions, scopes, qualifiers and
  their order, precision defaults, constant folding (wrapping, float),
  every built-in function overload, statements, counting (the examples of
  GLSL §11), static use and pruning, locations, link rules, the emitter
  (each transform, renaming, round trip: the emitted text checks again
  with the same reflection).
- **The page's shaders:** the voxel page's two programs (from
  `fixtures/js/sunvale`) compile and link, with the reflection that the
  page needs.
- **The probe:** the cases `compile`, `link`, `reflection` of
  `tools/probes/webgl-design.json` with Chromium's answers (status, first
  error line, link status, active names, sizes, locations), as a data
  test of `swb-glsl`.
- **The recorded cases** (section 7).
- **Hostile shaders:** 100,000 nested parentheses; 100,000 nested blocks;
  a macro bomb of 40 levels that doubles at each; 1,000 nested `#if`; a
  source of 1,048,577 characters and one of 1,048,576 that is valid; a
  token of 1,025 and of 10^6 characters; 100,000 declarations; 4,097
  functions; a call chain of 4,096 functions and a recursion cycle of
  4,096; arrays of 2^31-1 elements; a struct nested 1,000 deep; 100,000
  `#define`s. Each gives a verdict (most an error that names the limit)
  without a panic, on a thread with a 2 MiB stack (the test's own
  thread), and in time linear in the input (no timing assertion; the
  limits make it so).

### 9. Amendment of M23 step 4 (4a and 4b): measured front-end facts

Step 4b measured 84 more shaders in Chromium (probe case `front-end`,
SwiftShader and llvmpipe agree on all) and step 4a recorded the Khronos
pages. These facts change or add to sections 2, 6 and 7:

- **Lines** (section 2, "Source and characters"): CR, LF and CR LF end
  one line each; LF CR ends two lines, as in Chromium (GLSL §3.1 makes it
  one). A NUL character ends the source: Chromium compiles code that has
  a NUL after it (GLSL §3.1).
- **`#pragma`** (section 2, "Preprocessor"): `optimize` and `debug` with a
  value other than `on` or `off` are an error (`invalid pragma value - 'on'
  or 'off' expected`). `#pragma` alone and `#pragma STDGL` with any tokens
  are silent. `#undef` of a `GL_` name that is not predefined is silent.
- **`#version`** (section 2, "Version"): `#version 100` is GLSL ES 1.00
  (rejected, section 1). A `#version 300` without `es` gives `'\n' :
  invalid version directive`; another token after `es` gives `'TOKEN' :
  unexpected token`. A byte-order mark (U+FEFF) before `#version` is a
  character outside the set: `ERROR: 0:1: '?' : syntax error`, not the
  GLSL ES 1.00 rejection.
- **Anonymous structs** (section 2, "Parser"): accepted, as Chromium does,
  although GLSL §4.1.8 does not support them. A struct definition inside
  another struct is an error.
- **`#` in the token stream**: a `#` that reaches the parser (made by a
  macro, or after other tokens on its line) gives `'#' : invalid
  character`, as Chromium.
- **Nesting** (section 2, "Limits"): Chromium compiles 300 nested
  parentheses and fails 300 nested blocks with `Expression too complex.`
  without a place. swb keeps one limit of 256 levels for all nesting, so
  for parentheses it departs from Chromium. The token budget also counts
  the tokens that macro arguments take while they are collected and
  substituted, so that nested calls of function-like macros cannot take
  more work or memory than the budget allows.
- **Log** (section 6): a syntax error at the end of the source is reported
  at the line of the end with the token `''`; `1:1` is only for a source
  without any external declaration.
- **Reserved words** (section 2, "Tokens"): the full list of GLSL §3.8
  applies, including `sizeof`, `cast`, `namespace` and `using`
  (`Illegal use of reserved word`). `packed`, `shared`, `buffer`,
  `precise` are identifiers in GLSL ES 3.00 (measured), so the emitter's
  renaming (section 5) stays needed for drivers that reserve them.
- **The recording** (section 7): the wrapper does not wrap the queries.
  After each `compileShader` and `linkProgram` it calls
  `getShaderParameter`, `getShaderInfoLog`, `getProgramParameter` and
  `getProgramInfoLog` itself, so every compile and link is recorded. It
  takes the attached shaders from `getAttachedShaders` and keeps only the
  `bindAttribLocation` calls that WebGL 2 accepts. It does not ask
  `getUniformLocation` for names over 256 characters (that changed a
  page's result). A shader whose `#version` is not at the start of line 1
  is recorded as GLSL ES 1.00 with the mark `misplaced_version`, because
  Chromium compiles it as GLSL ES 1.00 after the error. The data: 795
  compiles (769 GLSL ES 3.00, 26 GLSL ES 1.00) and 447 links; the two
  renderers agree on every status and first error line.

### 10. Amendment of M23 step 4c: measured semantic facts

Step 4c measured 57 more shaders (probe case `semantics`; SwiftShader and
llvmpipe agree unless noted). These facts change sections 2, 3 and 6:

- **Errors after the parse** (section 2, "Order of work"). Recursion is
  found after the parse for every function, called or not, and reported
  without a place: `ERROR: Recursive function call in the following call
  chain: g <- f <- g`. Section 2 said direct recursion is reported at the
  call: that was wrong. A function that `main` reaches and that has no
  definition is an error without a place, `ERROR: Function f() called by
  main() is undefined`; a prototype that no code calls is fine. With more
  than one fragment output, each output without `layout(location)` is an
  error after the parse, the first at its own line. swb checks the
  fragment outputs (missing locations, range, conflicts) after the parse.
  The order of these errors in one shader is not measured.
- **`?:`** (sections 2 and 3): rejected on any struct, not only on structs
  that hold arrays (`ternary operator is not allowed for structures in
  ESSL 1.0 and webgl`). WebGL 2 §6.26 names only structs with arrays;
  swb follows Chromium.
- **`switch`**: a statement before the first label is an error at the
  line of that statement, a label at the end of the body an error at the
  line of `switch`, both with the token `switch`; a label inside a nested
  block is `case and default labels need to be inside switch statements`.
- **Global initializers** must be constant expressions in GLSL ES 3.00 too
  (`global variable initializers must be constant expressions`); calls of
  built-ins with constant arguments and `const` variables are constant.
  Section 3 said this rule (WebGL 1 §6.33) is for GLSL ES 1.00 only.
- **Names of built-in functions**: a global variable may have one (`float
  sin;` compiles); a local one hides the function (`'sin' : function name
  expected` at a call); a user function with a built-in's name is an error
  (`Name of a built-in function cannot be redeclared as function`).
- **Precision** (section 2): an expression without a precision is not an
  error; only declarations need one (struct members, parameters and
  return types included).
- **`invariant` after a use**: the renderers differ. SwiftShader accepts
  it; llvmpipe fails in Mesa (the driver's log reaches the page through
  Chromium). swb rejects it, as GLSL §4.6.1 says: a departure from
  SwiftShader's answer. The emitter of section 5 can then always put
  `invariant` on the declaration.
- **Other facts**: `invariant out` in a fragment shader compiles; equality
  of arrays and of structs with arrays compiles; `layout(location = 16)`
  on a vertex input is a compile error (`Attribute location out of
  range`).
- **Messages** (section 6): swb uses Chromium's recorded text for about 20
  more errors (the list is in `crates/glsl/src/sema/`), some with a leading
  space as Chromium writes them.
- **The score** (section 7): 762 of 769 GLSL ES 3.00 compile statuses equal
  Chromium's (the 7 others are uniform blocks, rejected on purpose), 297
  of 297 first error lines of the compiles that both reject, 26 of 26
  GLSL ES 1.00 compiles rejected. `just glsl-scores [--update] [--list]`.

### 11. Amendment of M23 step 4d: measured link facts

Step 4d measured 75 programs (probe case `link-rules`; SwiftShader and
llvmpipe agree unless noted). These facts change sections 2, 4, 5 and 6:

- **Counting at link** (sections 2 and 4): Chromium compiles shaders over
  the limits and fails the link. Every declared vertex input takes a
  location, used or not (17 declared inputs fail: `Too many attributes
  (a16)`); a matrix whose columns pass the last location fails the link
  (`Attribute (m) at location 14 is too big to fit`); `layout(location =
  16)` stays a compile error. Samplers per stage count only when used;
  uniform vectors per stage; varyings: only the fragment shader's used
  inputs, with `gl_FragCoord` and `gl_PointCoord`. swb counts all of these
  at link, with Chromium's sentences. Section 2 said compile errors.
- **Attribute locations** (section 4): `layout(location)` wins over
  `bindAttribLocation` of the same name (OpenGL ES 3.0.6 §2.12.5;
  measured). Section 4 said this is an error: that was wrong. Aliasing by
  bindings fails also when one input is unused. `getActiveAttrib` lists
  `gl_VertexID` and `gl_InstanceID` (type `INT`, location -1) when used.
- **Static use** (section 4): a constant condition of `?:` excludes the
  other operand; `while (false)` does not; a name that only `length()`
  reads is not used. Chromium also drops statements without effect
  (`texture(s, p);` as a statement, `switch (x) {}`) before it decides
  static use; swb does not (GLSL §3.10.1), so 7 of 427 Khronos links list
  one more active uniform than Chromium. Backlog.
- **Unused declarations that differ** (section 4): a varying pair that
  differs in type or interpolation and that the fragment shader does not
  use, or a uniform pair of different precision: SwiftShader links,
  llvmpipe fails in Mesa. swb fails them with Chromium's sentence, because
  the driver sees the emitted declarations.
- **Link log** (sections 4 and 6): more of Chromium's sentences
  (`Interpolation types of varying ...`, `Array sizes of ...`, `Field names
  of ...`, `Structure names of uniform ...`, `Precisions of uniform 'u'
  member 'u.f' differ ...`). The varyings are checked first; with a
  varying error the log has no uniform error.
- **Reflection names** (section 4): arrays of structs are listed per
  element (`s[0].f`, `s[0].g[0]`, `s[1].f`), nested members by path; a
  struct uniform is active as a whole. `getUniformLocation` accepts
  leading zeros (`arr[01]`), not `arr[+1]`, `arr[ 1]` or `arr[-1]`;
  `s`, `s[0]` and `s.f` of an array of structs have no location.
  `getFragDataLocation` of `layout(location = 1) out vec4 o[2]`: `o` and
  `o[0]` 1, `o[1]` 2; an unused output -1.
- **Emitted text** (section 5): fragment outputs lose `invariant` (GLSL ES
  3.00 has no grammar for it with `layout`, and it has no effect there);
  fragment shaders get `precision mediump float;` in the header; struct
  definitions move to global scope (their names are renamed, so they
  cannot collide); zero values of arrays and structs come from helper
  functions.
- **The score** (section 7): 430 of 434 GLSL ES 3.00 link statuses equal
  Chromium's (the 4 others need uniform blocks), 13 of 13 GLSL ES 1.00
  links rejected; of the 427 links that both make, the reflection is equal
  in attributes, attribute locations, uniform locations and fragment
  outputs (427), and in the active uniforms in 420. Every emitted shader
  of the recorded and probe programs compiles in Chromium (1,487 of 1,487)
  and every emitted program links (467 of 467), on llvmpipe and
  SwiftShader (`docs/testing.md`, "The emitted text in Chromium").

## Consequences

- Every shader that reaches the driver is text that swb wrote. The
  verdict, the log and the reflection are the same on every driver.
- A shader that the driver rejects after the checker accepted it is a
  checker bug; the driver test of section 7 looks for them, and ADR 0060
  section 3 says what the page sees.
- GLSL ES 1.00 shaders and uniform blocks fail in M23; pages that use them
  fail to draw (backlog).
- The log has only the first error; status and first error line follow
  Chromium.
- The checker is a separate crate without dependencies, so it can be
  tested and scored without a browser or a GPU.
