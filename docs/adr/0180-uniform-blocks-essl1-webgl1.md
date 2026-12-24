# ADR 0180: Uniform blocks, GLSL ES 1.00 and WebGL 1

- Status: accepted (2026-12-24)
- Applies to: `crates/glsl`, `crates/gl-ffi`, `crates/gpu`,
  `crates/gpu-ipc`, `crates/web/src/webgl`
- Amends: ADR 0060 section 10 (the members and shaders that were "not in
  M23"), ADR 0061 sections 1, 4 and 5 (the scope of the checker), ADR 0179
  section 5 (what the layer of macOS makes up).

## Context

ADR 0060 and ADR 0061 left three parts of the shader side of WebGL out:
uniform blocks with uniform buffer objects, GLSL ES 1.00, and WebGL 1
contexts. A shader with a uniform block or of GLSL ES 1.00 did not
compile, and `getContext('webgl')` gave `null`. Pages need all three: map
libraries keep their matrices in uniform buffers, most pages on the web
still have GLSL ES 1.00 shaders, and many ask for a WebGL 1 context
first.

This ADR adds them in three steps, one section group each. Sections 1 to
4 are the uniform blocks (step 1), section 5 is GLSL ES 1.00 (step 2).
The section for WebGL 1 comes with its step.

All behaviour of Chrome that this ADR names is measured in Chrome 159 on
macOS (headless), with the probe cases of `tools/probes/webgl-shaders.json`;
the behaviour of Apple's OpenGL is measured on its software renderer and
on the accelerated renderer of an Apple M1 Max (macOS 26.4). No source of
another browser, of ANGLE, of Mesa or of an engine was read (ADR 0021).
The Khronos conformance pages were opened as web pages, in Chrome and in
swb; their verdicts are in the section "Measurements".

## Decision

### 1. Uniform blocks in the checker

`swb-glsl` parses, checks, links, reflects and emits uniform blocks (GLSL
ES 3.00 §4.3.7 and §4.3.8.2).

**The front end** (`parser/`, `sema/blocks.rs`). A block is `layout(...)
uniform Name { members } instance[n];`. The block name is in the global
name space and names no value. The members of a block without an instance
name are global variables; an instance name is one variable whose type
is the block, and the members are reached through it. An array of blocks
is indexed with a constant expression only. The checks and the words of
the errors are Chrome's (probe cases `uniform-block-compile` and
`uniform-block-lines`: 212 compiles): the qualifiers that a block and a
member take, the types that a member may have (no samplers, no
initializers, a struct that was defined before), the names, the array
sizes.

**The layout is std140, always.** WebGL 2 §6.25 allows no other layout,
and Chrome rejects `shared` and `packed` (`'shared' : Only std140 layout
is allowed in WebGL`). So the checker needs no layout of a driver: it
computes the offsets itself (`link/std140.rs`, the ten rules of OpenGL ES
3.0.6 §2.12.6.4). `row_major` and `column_major` are
taken at the global scope, on a block and on a member, and decide the
strides of matrices.

**The data size of a block is the end of its last member**, not rounded
up: `{ vec4; float; vec3 }` is 44 bytes in Chrome. A page may draw with a
buffer of exactly that size (section 4 has what that costs on macOS).

**The link** (`link/blocks.rs`). Two blocks of one name in the two stages
must match: the number of members, the array size, an instance name in
both or in neither, the matrix packing, and member by member the name,
the type, the array size, the precision and the packing. A block that a
stage does not use is checked too. A member without an instance name
must not have the name of a uniform of the other stage, or of a member of
another block there. The link sentences are Chrome's (probe cases
`uniform-block-link` and `uniform-block-link-order`: 117 links, all with
Chrome's status and log, and for a linked program Chrome's reflection).

**Every block is active**, used or not, with all its members: std140
leaves the driver nothing to remove. The blocks are listed for the vertex
shader first, then those that only the fragment shader has; in a stage
the blocks that are not arrays come first, then the elements of the
arrays (`B[0]`, `B[1]`). The uniforms of the blocks come after the
uniforms of the default block. A member is named `member`, or
`Block.member` when the block has an instance name (the block's name, not
the instance's).

**The limits** are four new fields of `Limits`:
`max_vertex_uniform_blocks`, `max_fragment_uniform_blocks`,
`max_combined_uniform_blocks` and `max_uniform_block_size`. Each element
of an array of blocks counts, used or not. The context sets them from its
own limits (section 2).

**The emitted text** (`emit/blocks.rs`) is the same in both dialects:

```glsl
layout(std140) uniform _bBlock {
  layout(row_major) highp mat4 _um;
  highp vec4 _uv[2];
} _uinstance[2];
```

The block is `_b` + the page's name (`_h` + a hash for a name of more
than 1000 characters), so that both stages and the GPU process name it
the same. The members and the instance are `_u` + the page's name, as
uniforms are. The packing is written on each matrix and struct member, so
that the text does not depend on a default. A dynamic index into an
array of a block is clamped as every other index is (ADR 0061 section 5):
the bytes that a shader reads of a block are always inside the block's
data size.

`Unsupported::UniformBlocks` is gone.

### 2. Uniform buffers in the context

`crates/web/src/webgl/uniform_buffers.rs` has the state and the rules;
`uniform_buffer_bindings.rs` the script side.

- **The bindings.** `UNIFORM_BUFFER` is a buffer target of every buffer
  call. `bindBufferBase` and `bindBufferRange` set a binding point and
  the generic binding; `getIndexedParameter` answers `UNIFORM_BUFFER_BINDING`,
  `_START` and `_SIZE`. A range may end after the buffer, and the buffer
  may get another size after the bind: only a draw checks. The errors are
  Chrome's (probe case `uniform-buffer-calls`): `INVALID_VALUE` for an
  index past `MAX_UNIFORM_BUFFER_BINDINGS`, for a size below 1 and for an
  offset that is negative or not a multiple of
  `UNIFORM_BUFFER_OFFSET_ALIGNMENT`; `INVALID_OPERATION` for a size or an
  offset that 31 bits do not hold, for an element array buffer, for a
  deleted buffer and for a buffer of another context; with `null` nothing
  but the index is checked. `deleteBuffer` clears every binding point of
  the buffer.
- **The queries.** `getUniformBlockIndex`, `getActiveUniformBlockName`,
  `getActiveUniformBlockParameter` and the block names of
  `getActiveUniforms` (`UNIFORM_BLOCK_INDEX`, `UNIFORM_OFFSET`, the
  strides, `UNIFORM_IS_ROW_MAJOR`) answer from the checker's link, never
  from the driver. `getUniformLocation` of a member of a block is `null`.
  The errors are Chrome's (probe case `uniform-block-program-calls`).
- **`uniformBlockBinding`** keeps the binding point of each block in the
  program's state. A link sets them all to 0 again.
- **The draw rule** (WebGL 2 §5.26). A draw needs, for each active block
  of the program, a buffer at the block's binding point whose bytes are
  at least the block's data size: the whole buffer for `bindBufferBase`,
  for a range the part of it that lies inside the buffer. Else the draw
  is `INVALID_OPERATION` and nothing is recorded. The size of the buffer
  is the one that it has at the draw. The rule is one of the state checks
  of a draw (`draws.rs`, `draw_state`), with the attribute and sampler
  rules.
- **The limits** that a page sees are the driver's, at most swb's caps
  (`limits.rs`): 72 binding points, 14 blocks for a stage, 45 combined, a
  block of 65,536 bytes.

A uniform of a block has no location and no value in the program. The
link record for the GPU process lists only the uniforms of the default
block.

### 3. The protocol and the GPU process

Two new records (`swb-gpu-ipc`, `command.rs`; the numbers 120 and 121):

- `BindUniformBuffer { index, buffer, range }`: `bindBufferBase` (no
  range) or `bindBufferRange`. The decoder refuses an index of 256 or
  more and a buffer that does not exist.
- `UniformBlockBinding { program, block, binding }`: `block` is the
  emitted name of the block. The GPU process asks the driver for the
  block's index (`glGetUniformBlockIndex`) at each record, so it keeps no
  list of blocks; a name that the driver does not have is ignored.

`BufferTarget::Uniform` is a target of the buffer records.

The GPU process does not trust the browser's side (ADR 0060 section 11).
The layer `swb-gl-ffi` (`uniform_blocks.rs`) checks the arguments with
the rules of OpenGL ES 3.0.6 §2.10.1.1 before the driver gets a call: the
index against the driver's count, the range (a size above 0, an offset
that is a multiple of the driver's alignment, values that fit), the block
and the binding point of `glUniformBlockBinding`. A record that fails a
check ends its context, as every bad record does. A draw whose block has
no buffer or too few bytes is a thing that the browser's side never
records; what a channel gets that sends one:

- **Linux**: the driver has robust buffer access (ADR 0060 section 8),
  so the read stays inside the buffer; the values that the block gets are
  not defined.
- **macOS**: section 4.

### 4. macOS: the check of every draw, and padded storage

Apple's OpenGL has no robust buffer access (ADR 0179 section 5). A
uniform block whose buffer is missing or too small would make the driver
read other memory. So the layer checks the blocks of every draw itself
(`gl-ffi/src/mac/uniform_blocks.rs`), next to the vertex check:

- The page's indexed bindings do not go to the driver when the page makes
  them. The layer keeps them in a shadow (the buffer by name and serial
  number, the range).
- Before each draw the layer asks the driver for the program in use, its
  link status and its active blocks, and for each block for its binding
  point and its `UNIFORM_BLOCK_DATA_SIZE`. It takes the page's binding of
  that point and the size that the driver has for the buffer. If the
  bytes that the binding gives are fewer than the block's, the draw does
  not reach the driver: `INVALID_OPERATION`, and the context lives.
- Else it makes the driver's binding of the point that buffer with
  exactly the bytes that lie inside it, and asks the driver that it has
  them. So the driver never has a range of a draw that leaves its buffer,
  whatever the page did after the bind (`bufferData` with a smaller size,
  `deleteBuffer`, another range).
- A program in use whose last link failed is refused: its queries
  describe the failed link, not the code that would run.

**Padded storage.** Apple's drivers report `UNIFORM_BLOCK_DATA_SIZE` as a
multiple of 16 bytes (48 for the block of 44 bytes above), and read that
much. Chrome lets a page draw with 44 bytes. So on macOS every
`glBufferData` (but that of an element array buffer) asks the driver for
a multiple of 16 bytes and sets the bytes after the buffer's size to
zero. The check of a block counts this storage; everything else (the
vertex check, the ranges of the buffer calls) uses the size that the page
gave. The cost is at most 15 bytes for a buffer.

So the layer's rule is memory safety: the driver reads inside the storage
of the buffer. The rule of WebGL (the exact size, `INVALID_OPERATION`) is
the browser side's. They differ only for a channel that does not keep the
rules: a buffer of 8 bytes for a block of 16 draws there with zeros after
the 8 bytes.

The cost of the check is 3 driver queries for a draw of a program without
blocks and about 5 more for each block. A cache for each program is a
backlog item.

### 5. GLSL ES 1.00 in the checker

A shader without a `#version` line, or with `#version 100`, is GLSL ES
1.00 (`Version::Es100`). The checker takes it in a WebGL 2 context and in
a WebGL 1 context, and writes it for the driver as it writes a GLSL ES
3.00 shader: the same tree, the same results of the checks
(`types::Info`), the same two dialects (GLSL ES 3.00, and GLSL 4.10 for
Apple's driver). So the emitter, the link and the reflection have one
path, and the parts of the two versions that differ are in their own
files: `sema/essl1.rs` (the rules), `sema/builtins_essl1.rs` (the
built-in functions) and `emit/essl1.rs`.

**What the context tells the checker** (`Limits`): `webgl1` (the context
is WebGL 1), `token_length` (256 in WebGL 1, §6.24; 1,024 in WebGL 2) and
`extensions`, one flag for each of the four shader extensions that the
context has enabled (`OES_standard_derivatives`, `EXT_shader_texture_lod`,
`EXT_frag_depth`, `WEBGL_draw_buffers`). A WebGL 2 context sets none: its
`#extension` lines for them are not supported there (`'GL_EXT_frag_depth'
: extension is not supported`, a warning for `enable` and an error for
`require`), as in Chrome.

**The language** (GLSL ES 1.00 §3 to §8, and WebGL 1 §4.3, §6.x):

- `attribute` (vertex shaders, global, float types, no arrays, no
  structs) and `varying` are the inputs and outputs of the tree
  (`Storage::In`, `Storage::Out`), so the link pairs them as it pairs
  `out` and `in`. The built-in variables are those of §7: `gl_Position`,
  `gl_PointSize`, `gl_FragCoord`, `gl_FrontFacing`, `gl_PointCoord`,
  `gl_FragColor`, `gl_FragData`, `gl_DepthRange`, the eight constants, and
  `gl_FragDepthEXT` with its extension.
- The built-in functions are those of §8 (no `texture`, no integer
  functions, no `round` or hyperbolic functions): `texture2D`,
  `texture2DProj`, `textureCube`, with a bias in fragment shaders only and
  the `Lod` forms in vertex shaders only; `dFdx`, `dFdy` and `fwidth` with
  `GL_OES_standard_derivatives`; the `LodEXT` and `GradEXT` forms with
  `GL_EXT_shader_texture_lod`. A function of an extension that the shader
  did not enable is `extension is disabled`; with `warn` it is a warning.
  Each overload carries the name that GLSL ES 3.00 has for it, which the
  emitter writes.
- The keywords, the reserved words and the numbers are those of §3
  (`in`, `out` and `inout` only for parameters; no `uint`, no `1u`, no
  `1.0f`; `switch`, `flat`, `sampler3D` and the others are reserved; the
  words that GLSL ES 3.00 added are names). The operators `%`, `<<`,
  `>>`, `&`, `|`, `^`, `~` and their assignments are errors. An array
  has no constructor, no `length()`, no `=`, no `==`; a struct that holds
  an array has none either.
- Precisions (§4.5.3): a fragment shader has no default precision for
  `float`, so a declaration of a float type without a precision and
  without `precision mediump float;` is the error `No precision specified
  for (float)`.
- **Appendix A, as WebGL 1 requires it** (§4.3, measured: a WebGL 2
  context does not apply it to its GLSL ES 1.00 shaders). `while` and
  `do` loops are errors (`This type of loop is not allowed`). A `for`
  loop has one loop index of type `int` or `float`, initialized with a
  constant expression, compared with a constant expression, changed by
  `++`, `--`, `+=` or `-=` with a constant, and not assigned in the body.
  An index of an array, vector or matrix is a constant expression or is
  made of constants and loop indices; a vertex shader may index a uniform
  with any expression. Each part of the `for` header is checked when it
  is complete, so the first error of a shader is Chrome's.
- A global initializer may name uniforms and other globals and call
  built-in functions, with the warning `global variable initializers
  should be constant expressions` (Chrome keeps this for old pages; §4.3
  wants constants). It may not name an attribute, a varying or a built-in
  variable, write to a variable, or call a user function, a texture
  function or a derivative.
- A sequence of constant expressions is a constant expression with the
  value of its last operand (`float a[(2, 3)]` has 3 elements, measured);
  in GLSL ES 3.00 it is none. The emitted text has the last operand only.
- `float, a;` (an empty declarator before the list) compiles in both
  versions, as in Chrome; the grammar has no such form.
- A function with a return type needs a `return` statement (`Function
  does not return a value`, also in GLSL ES 3.00, measured). A function
  cannot have the signature of a built-in function.

The words and the places of the errors are Chrome's: 978 compiles in
three contexts (WebGL 1, WebGL 1 with the four extensions, WebGL 2) give
the same status, and the same log up to the first error but for 7 cases
(`tests/essl1.rs`).

**The fragment colors** (measured with draws into two color buffers):

| Shader | Context | Outputs |
|---|---|---|
| `gl_FragColor` | every | location 0 only |
| `gl_FragColor`, `#extension GL_EXT_draw_buffers` on | WebGL 1 with the extension | every draw buffer gets the color |
| `gl_FragData[i]`, the directive on | WebGL 1 with the extension | an array of `MAX_DRAW_BUFFERS`; an element that is not written is zero |
| `gl_FragData[0]`, no directive | WebGL 1 with the extension | element 0 goes to every draw buffer |
| `gl_FragData[0]` | WebGL 2, WebGL 1 without the extension | location 0 only; another index is an error |

The link gives these as the outputs of the program, and the draw rule of
WebGL 2 uses them as it uses declared outputs: a draw buffer with an
image and without an output of the program is `INVALID_OPERATION`. This
holds for the canvas too: a program whose fragment shader writes no color
cannot draw while the color mask is not all false (measured in WebGL 1
and in WebGL 2). `getFragDataLocation` of the three names is -1.

**The emitted text** (`emit/essl1.rs`). `gl_FragColor` is the output
`_oc` and `gl_FragData` the output array `_od`, both at location 0;
`gl_FragDepthEXT` is `gl_FragDepth`. They start at zero. A color for
every draw buffer is an output array, and the page's `main` gets the
name of a user function: the emitter's `main` calls it and then copies
element 0 to the other elements, so a `return` in the page's `main` does
not skip the copy. The built-in constants are written as numbers (the
limits of the context; `gl_MaxDrawBuffers` is 1 in a WebGL 1 context
without the extension). A global initializer that is no constant
expression is an assignment at the start of `main`. An attribute that
the vertex shader does not use has no location (see the link), so its
declaration has no `layout`.

**Sampler arrays.** GLSL ES 1.00 takes `texture2D(s[i], p)` with a loop
index `i`; GLSL 4.10 does too, and there the index is clamped as every
index. GLSL ES 3.00 wants a constant expression. For that dialect the
call is a helper that selects the element with one `if` for each element
(`_e0(i, p)`); the helper stands before the function that calls it
first. A sampler element at a loop index in another place (an argument of
a user function) has no such form: the emission fails and the link
reports it (`swb: a sampler array with a variable index is supported only
as the sampler of a texture function`). On macOS such programs link.

**The link** of GLSL ES 1.00 shaders, where it differs from GLSL ES 3.00
(109 links measured in WebGL 1 and WebGL 2, and 20 more for the rules
below):

- An attribute that the vertex shader does not use is not active, takes
  no location and does not count against `MAX_VERTEX_ATTRIBS` (in GLSL ES
  3.00 it takes its location, measured in Chrome 159 too).
- The invariance of a varying must be the same in both stages. When the
  fragment shader does not name the varying, the program links and the
  log has the sentence. `invariant gl_FragCoord` needs `invariant
  gl_Position`, and `invariant gl_PointCoord` needs `invariant
  gl_PointSize`.
- A vertex shader and a fragment shader of different versions do not
  link: `Fragment shader version does not match other shader versions.`

Two rules changed for both versions, because Chrome 159 has them for
both: a fragment input that an uncalled function names needs its vertex
output, and the precisions of a uniform may differ when not both stages
use it. The second holds only where the emitted text has no precisions
(GLSL 4.10). Mesa fails such a program in the driver (the recorded
answers of Chromium 148 on llvmpipe), so with the GLSL ES 3.00 dialect
the link fails in the checker, with Chromium's sentence, as before.

## Known differences

- **`UNIFORM_BUFFER_OFFSET_ALIGNMENT` is 256 on macOS** (Apple's value;
  Chrome on the same machine: 16, Mesa: 16). A page that reads the limit
  works. A page that binds ranges at multiples of 16 without reading it
  gets `INVALID_VALUE`. The layer could copy such a range to an aligned
  place before a draw; not done.
- The limits: 14 uniform blocks for a stage (Chrome on this machine: 16),
  45 combined (32), 72 binding points (32), a block of 65,536 bytes
  (16,384).
- The order of the errors of a draw. Chrome 159 on macOS checks a
  negative count first, then the framebuffer, then the program's state
  (the blocks too), then the mode; swb checks the mode before the
  framebuffer and the state, as the recorded answers of Chromium 148 on
  Linux have it. So `drawArrays(badMode, ...)` without a buffer for a
  block is `INVALID_ENUM` in swb and `INVALID_OPERATION` in Chrome 159.
- A member with `row_major` that is not a matrix compiles in Chrome with a
  `WARNING:` line in the log; swb's log is empty.
- The words of some compile errors are those of Chromium 148 (ADR 0061
  section 6), where Chrome 159 has new ones; `tests/blocks.rs` lists the
  24 cases (`SAME_VERDICT`). Both reject.
- GLSL ES 1.00, compiles (`tests/essl1.rs`): `(a, b) = 1.0` compiles in
  Chrome; swb rejects it (a sequence is no l-value, GLSL ES 1.00 §5.8).
  Seven cases have other words for the same rejection (`#version 310 es`,
  a struct with an array as a return type, `gl_DepthRangeParameters` as
  a name, `##` in a macro, an array of 1e40 elements).
- GLSL ES 1.00, reflection: Chrome lists the members of `gl_DepthRange`
  that a shader uses as active uniforms; swb does not. Chrome lists the
  members of structs and the samplers after the other uniforms; swb
  lists every uniform in the order of the declarations (ADR 0061 section
  4).
- A struct uniform whose two definitions differ: Chrome names the first
  member that differs (`Precisions of uniform 'u' member 'u.f' differ`),
  swb the uniform (`Types of uniform 'u' differ`). Both fail the link.
- A fragment shader that only reads `gl_FragColor` (`vec4 t =
  gl_FragColor;`) cannot draw in Chrome (`INVALID_OPERATION`); in swb the
  name counts as a use and the draw runs.
- With the GLSL ES 3.00 dialect (Linux): the two link differences of
  section 5 (precisions of a uniform that one stage does not use; a
  sampler element at a loop index as an argument of a user function).
- macOS: Apple's GLSL compiler runs the right operand of `&&` and `||`
  (software renderer) and both branches of `?:` (both renderers) always.
  A shader with a write or a call with an effect in such an operand gives
  a wrong picture. The emitter does not rewrite them into `if`
  statements.

## Measurements

Chrome 159 and swb on macOS 26.4 (Apple M1 Max), 2026-12-24.

**Probe cases** (`tools/probes/webgl-shaders.json`; Chrome's answers for
the shader cases are in `crates/glsl/tests/data/chrome159-uniform-blocks.json`):

| Case | What | swb against Chrome |
|---|---|---|
| `uniform-block-compile`, `uniform-block-lines` | 212 compiles | every status equal; the first error line equal but for 24 cases with other words |
| `uniform-block-link`, `uniform-block-link-order` | 117 links | status, log and reflection equal, with Chrome's limits |
| `uniform-block-limits` | the limits | see "Known differences" |
| `uniform-buffer-calls` | 75 steps of the buffer calls | equal but for the steps that bind at an offset of 16 |
| `uniform-block-program-calls` | 75 steps of the program queries | equal but for the number of binding points |
| `uniform-block-draws` | 45 draws | equal but for the offsets of 16 and for the mode order; the pixels equal on both renderers |

**GLSL ES 1.00 (step 2).** Probe cases: `essl1-compile-1` to `-4`,
`essl1-compile-order`, `essl1-compile-order2`, `essl1-extra-compile` and
`essl1-extra-compile2` (978 compiles in three contexts: every status
equal, every log equal up to the first error but for 7 cases with other
words; 1 case rejected on purpose), `essl1-link-1`, `essl1-link-2` and
`essl1-extra-link` (129 links in two contexts: status, log, attributes
with locations and uniforms equal, with Chrome's limits; the differences
of the reflection are in "Known differences"), `essl1-frag-outputs` and
`essl1-canvas-outputs` (28 draws: equal on both renderers but for the
shader that only reads `gl_FragColor`). Chrome's answers are in
`crates/glsl/tests/data/chrome159-essl1.json`.

The Khronos pages of `conformance/glsl`, opened with `?webglVersion=2`
(swb had no WebGL 1 context at step 2; section 6 has the run in WebGL 1):

| Directory | Pages | Chrome 159 | swb |
|---|---|---|---|
| `bugs` | 51 | 51 | 49 |
| `constructors`, `functions`, `implicit`, `literals`, `matrices`, `preprocessor`, `reserved`, `variables` | 134 | 134 | 134 |
| `misc` | 121 | 120 | 119 |
| `samplers` | 4 | 4 | 3 |
| all | 310 | 309 | 305 |

The page that fails in Chrome too is `shader-with-double-underscore`
(both reject `a__b`). Of swb's 4 others, 2 ask for a WebGL 1 context by
hand, and 2 show a defect of Apple's GLSL compiler that the emitter does
not work around: `sequence-operator-evaluation-order` and
`shader-with-short-circuiting-operators` (the right operand of `&&` and
`||` and both branches of `?:` run always: with a write in them the
picture is wrong; on the software renderer for all three operators, on
the accelerated renderer for `?:`). `conformance2/glsl3` is at 53 of 60
with step 2 (before: 46): 5 of the 7 are the same defect.

The recorded Khronos shaders (`tests/khronos.rs`): the 26 compiles and
the 13 links with GLSL ES 1.00 have Chromium's status (before: all
rejected). The driver test compiles and links 2,036 cases on Apple's
software renderer, about 800 of them GLSL ES 1.00, with no failure.

Target pages: <https://threejs.org/examples/webgl_shaders_ocean.html>
(30 shaders, 2 of them GLSL ES 1.00) and
<https://threejs.org/examples/webgl_postprocessing_unreal_bloom.html>
(22 shaders) compile and link every shader and throw no script error.
Both pages draw into float textures and stay black until
`EXT_color_buffer_float` exists (not in this ADR). With float targets
replaced by RGBA8 in a test script, the bloom page draws on both
renderers and the ocean page on the accelerated renderer; on the software
renderer the ocean page ends at the GPU process's deadline.

**Apple's OpenGL 4.1** (software and accelerated renderer, the same):
`UNIFORM_BLOCK_DATA_SIZE` is a multiple of 16 (`{float}` 16, `{vec4;
float; vec3}` 48, `{mat3}` 48); a std140 block that no stage uses stays
active; the elements of an array of blocks are `B[0]`, `B[1]`;
`MAX_UNIFORM_BUFFER_BINDINGS` 80, `MAX_UNIFORM_BLOCK_SIZE` 65,536, 16
blocks for a stage, 80 combined, `UNIFORM_BUFFER_OFFSET_ALIGNMENT` 256.

**Khronos conformance pages** (opened as web pages; a page passes when it
says `TEST COMPLETE` and has no `FAIL` line), after step 1:

| Directory | Pages | Chrome 159 | swb |
|---|---|---|---|
| `conformance2/buffers` | 13 | 13 | 6 |
| `conformance2/uniforms` | 9 | 9 | 9 |
| `conformance2/glsl3` | 60 | 60 | 46 |

The 7 pages of `conformance2/buffers` that fail use transform feedback
buffers or pixel buffer objects; their uniform buffer parts pass. The
uniform block pages of `conformance2/glsl3` pass; the 14 that fail are
in the backlog (docs/roadmap.md, "WebGL"); with step 2, 7 fail.

**The recorded Khronos shaders** (`crates/glsl/tests/khronos.rs`): 769 of
769 compile statuses (before: 762) and 434 of 434 link statuses (before:
430) equal Chromium's. The driver test (`gpu_process_shaders`) compiles
and links 1,228 cases on Apple's software renderer, 112 of them the
uniform block cases, with no failure.

**Target page**: <https://maplibre.org/maplibre-gl-js/docs/examples/display-a-map/>
draws its map on both renderers (before: it stopped at the first uniform
block, `ProjectionUBO`).

## Consequences

- Pages with uniform buffers work on Linux and on macOS. The Linux path
  (the direct `glBindBufferRange`, no padding) was written with the
  macOS one and was not compiled or run (docs/port-differences.md).
- The checker owns the layout of uniform blocks. A driver that laid
  std140 out in another way than the specification would give wrong
  pictures, not unsafe reads.
- On macOS every buffer but an element array buffer has up to 15 bytes
  more storage than its size, and every draw costs some driver queries
  more.
- `crates/gl-ffi/tests/data/khronos-commands.txt` got five commands by
  hand (the tool that makes it needs `uv`, which the machine of this work
  does not have): `glBindBufferBase`, `glBindBufferRange`,
  `glGetUniformBlockIndex`, `glUniformBlockBinding`,
  `glGetActiveUniformBlockiv`, with the signatures of the Khronos
  registry. `swbtools khronos-registry` on Linux must give the same
  lines.
