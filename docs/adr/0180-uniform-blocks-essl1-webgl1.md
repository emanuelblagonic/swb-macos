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
Section 6 is WebGL 1 (step 3).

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

**The facts of a struct type are computed once** (`link/facts.rs`): its
std140 layout for both matrix packings, the cells that it takes in the
grid of uniform vectors, and its samplers. A value of a struct of structs
has more members than its source has bytes (four types of `k` members
each give `k^4` values from `4k` declarations), so no walk of the link
goes through the members of a value before a limit has shown that they
are few: the size of a block and the counts of the uniform vectors and
of the samplers come from the table.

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

The comparison runs before the limits, on as many declarations as two
sources of 1 MiB hold, so its work is linear in them: the blocks, the
uniforms and the varyings of the other stage are found by name in a map,
and two struct types that were compared without a difference are not
compared again (a set of pairs of types, for the types and for the
precisions).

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
  with any expression. The uniform is then the name itself (parentheses
  around it are allowed): the second index of `m[i][j]`, an array in a
  struct (`u.v[i]`) and a swizzle (`u.xyz[i]`) get the error `Index
  expression can only contain const or loop symbols` in Chrome too
  (probe case `essl1-uniform-index`, 71 shaders, the same answers in
  WebGL 1 and WebGL 2). Each part of the `for` header is checked when it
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

The words and the places of the errors are Chrome's: 1,077 compiles in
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

The rule of the index is for the array `gl_FragData` only. A component
of `gl_FragColor` (`gl_FragColor[1]`) and of an element
(`gl_FragData[0][1]`) takes every index that a vector takes, with or
without the directive (probe case `essl1-color-index`, 28 shaders; the
checker refused `gl_FragColor[1]` before this measurement).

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
not skip the copy.

**A fragment color at a variable index.** GLSL ES 1.00 takes
`gl_FragData[i]` and `gl_FragColor[i]` with a loop index `i`. GLSL ES
3.00 does not: an output that is an array takes a constant index only
(§4.3.6), and Chrome refuses a variable index of an output vector too,
so the checker does. For GLSL ES 3.00 the emitter writes such a shader
through a plain global (`_ov`, a `vec4` or an array of them): the page's
code reads and writes `_ov` in place of the output, the page's `main`
gets the name of a user function, and the emitter's `main` calls it and
then copies `_ov` to the outputs with constant indices. A `return` in
the page's `main` does not skip the copy; after a `discard` no output
counts. A shader with constant indices only has the text that it had,
and so has every shader in GLSL 4.10, which takes the clamped index.
`tests/essl1.rs` compiles the GLSL ES 3.00 text of every recorded shader
with the checker again (`emitted_text_compiles_again`).

The built-in constants are written as numbers (the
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
a user function), or of an array that is a member of a struct
(`u.t[i]`), has no such form: the emission fails and the link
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

### 6. WebGL 1

**One context, two versions.** `getContext('webgl')` and its old name
`getContext('experimental-webgl')` give a `WebGLRenderingContext`. It is
the `Context` of ADR 0060 with `Version::WebGl1`: the same shadow state,
the same records, the same GPU process, the same driver context (OpenGL
ES 3.0 or OpenGL 4.1). A canvas has one context: after a context of one
version, the id of the other version gives `null` (measured). A restored
context keeps its version.

The interface is in `crates/web/idl/webgl.idl` as the specification has
it (WebGL 1 §5.14: the mixins `WebGLRenderingContextBase` and
`WebGLRenderingContextOverloads`), with the constant `RGB8`, which
Chromium has. `swb-webidl` got `[LegacyNoInterfaceObject]` for the
extension interfaces, which have no name on the global object.

**Members** (`webgl1_members.rs`). A member with the same signature in
both interfaces calls the member of `WebGL2RenderingContext`. Where WebGL
1 takes fewer values of an enumeration, the member asks `webgl1::has`
(22 roles: buffer targets and usages, capabilities, blend equations and
factors, hints, pixel store names, texture targets and parameters,
attribute types and names, index types, program names, framebuffer
targets and attachments, renderbuffer formats and names, the formats and
types of `readPixels` and `copyTexImage2D`, the names of `getParameter`)
and passes a value that no version has (`NO_ENUM`) in place of a value
that only WebGL 2 has. The shared code then reports `INVALID_ENUM` at the
place of its own check, so the order of the errors of a call is one for
both versions. The shared code asks the context for its version only
where a rule differs and is no enumeration:

- `getParameter`: the 89 names of WebGL 1 and those of the enabled
  extensions; `VERSION` is `WebGL 1.0 (OpenGL ES 2.0 swb)` and
  `SHADING_LANGUAGE_VERSION` is `WebGL GLSL ES 1.0 (OpenGL ES GLSL ES 1.0
  swb)` (the form of Chromium's strings). The limits are those of the
  WebGL 2 context.
- `blendColor` clamps its values to 0..1 (OpenGL ES 2.0.25 §4.1.6).
- A name of an attribute or a uniform has at most 256 characters (WebGL 1
  §6.21; WebGL 2: 1,024).
- `uniformMatrix*fv` with `transpose` true is `INVALID_VALUE`.

**Shaders.** The checker gets `Limits::webgl1`, a token length of 256,
and one flag for each shader extension that the page enabled
(`Context::webgl1_checker_limits`). A WebGL 1 context takes GLSL ES 1.00
only: it refuses a shader with `#version 300 es`. An
`#extension` directive after the first token is a warning, but an error
when it disables (`extension directive with disable behavior must occur
before any non-preprocessor tokens`, measured).

**Textures** (`webgl1_textures.rs`). `texImage2D` takes the unsized
formats with the types `UNSIGNED_BYTE`, `UNSIGNED_SHORT_5_6_5`,
`UNSIGNED_SHORT_4_4_4_4` and `UNSIGNED_SHORT_5_5_5_1`; the internal format
is the format. `image_format` turns the arguments of a call into those of
WebGL 2 so that the shared code gives Chromium's error for each wrong
argument (an unknown internal format: `INVALID_VALUE`; an unknown format
or type: `INVALID_ENUM`; a pair that does not fit: `INVALID_OPERATION`).
`texSubImage2D` takes the format and the type of the image only, for
views and for image sources. The rules for sides that are no powers of
two (§6.10):

- a level above 0 with such a side is `INVALID_VALUE`, and
  `generateMipmap` of such a base level is `INVALID_OPERATION`;
- a draw samples such a texture as opaque black unless its minifying
  filter is `NEAREST` or `LINEAR` and both wrap modes are
  `CLAMP_TO_EDGE`. The drivers sample these textures. So for the record
  of the draw the context takes each such texture that a sampler of the
  program names from its unit (`ActiveTexture`, `BindTexture` with no
  texture) and binds it again after the draw. A unit without a texture
  samples opaque black in OpenGL ES 3.0 and in OpenGL 4.1 (the GPU
  process test checks it on the driver).

**Framebuffers** (`webgl1_framebuffers.rs`). `DEPTH_ATTACHMENT`,
`STENCIL_ATTACHMENT` and `DEPTH_STENCIL_ATTACHMENT` are three attachment
points (WebGL 1 §6.8). The shadow keeps the three beside the depth and
the stencil point of the driver and gives the driver the image of the
depth point, or else of the depth-stencil point, as its depth attachment,
and the same for stencil. `checkFramebufferStatus` in Chromium's order:
more than one of the three points with an image is
`FRAMEBUFFER_UNSUPPORTED`; then each attachment
(`FRAMEBUFFER_INCOMPLETE_ATTACHMENT`: an image of the wrong kind for its
point, no size); then color images of different formats or one image at
two points (`FRAMEBUFFER_UNSUPPORTED`, with `WEBGL_draw_buffers`); then
different sizes (`FRAMEBUFFER_INCOMPLETE_DIMENSIONS`). A texture level
above 0 is `INVALID_VALUE` without `OES_fbo_render_mipmap`.

**Draws.**

- No primitive restart: the largest index of a type is a vertex. The new
  record `PrimitiveRestart { on }` (number 122) is the first record of a
  WebGL 1 context. On macOS the layer turns `GL_PRIMITIVE_RESTART` off,
  and its index check counts the largest index too; it keeps the maxima
  of the two modes apart. On Linux the record turns
  `GL_PRIMITIVE_RESTART_FIXED_INDEX` off. The browser's own index check
  (`draws.rs`) has the same two modes. A WebGL 2 context sends no such
  record: what it does is unchanged.
- The index type `UNSIGNED_INT` needs `OES_element_index_uint`.
- Attribute 0 needs no array, as in WebGL 2: a draw with attribute 0
  disabled reads its current value. OpenGL ES 3.0 and the core profile
  of OpenGL 4.1 have no special attribute 0, so the layer makes nothing
  up (measured with `webgl1-draws`).
- There is no vertex array object but the default one without
  `OES_vertex_array_object`, and no divisor without
  `ANGLE_instanced_arrays`. A draw with instances needs an active
  attribute of the program with the divisor 0, enabled or not; a program
  without attributes has none (`INVALID_OPERATION`, measured).
- An enabled array that the program reads must hold the last vertex of
  the draw (with a divisor: the last instance), or the draw is
  `INVALID_OPERATION` (WebGL 1 §6.6). This check (`array_bounds.rs`) runs
  on macOS only, and there for both versions: the GPU process of macOS
  does not do such a draw (ADR 0179 section 5), and before this ADR its
  error came after the call. Chrome 159 on macOS answers the same in
  both versions (measured). On Linux the driver has robust buffer access
  and the draw runs, as in Chromium there. The check is the answer for
  the page only. The GPU process checks every draw itself.

**Extensions** (`webgl1_extensions.rs`). The eleven extensions whose
features the WebGL 2 context has: `ANGLE_instanced_arrays`,
`EXT_blend_minmax`, `EXT_frag_depth`, `EXT_shader_texture_lod`,
`EXT_sRGB`, `OES_element_index_uint`, `OES_fbo_render_mipmap`,
`OES_standard_derivatives`, `OES_vertex_array_object`,
`WEBGL_depth_texture` and `WEBGL_draw_buffers`. They are a table with a
hook in `getExtension` and `getSupportedExtensions` of a WebGL 1 context
(a WebGL 2 context gets nothing from the table). `getExtension` sets a
bit of the context (`Enabled`) and gives one object for each extension,
the same at every call. The members of an extension object call the
member of WebGL 2 with the feature, on their context; after a loss they
set `INVALID_OPERATION` and do nothing. The formats of
`WEBGL_depth_texture` and `EXT_sRGB` are sized formats of WebGL 2 for the
shared code (`DEPTH_COMPONENT16`, `DEPTH_COMPONENT24`,
`DEPTH24_STENCIL8`; `SRGB8`, `SRGB8_ALPHA8`); a depth texture takes no
pixels, no level above 0 and no cube face, and an sRGB texture no
`generateMipmap`.

**Rules that changed for both versions**, because Chrome 159 has them for
both and the Khronos pages need them:

- `RED_BITS` to `STENCIL_BITS` are those of the bound draw framebuffer:
  of the image at color attachment 0 (0 when it is not color-renderable),
  at the depth point and at the stencil point.
- The GPU process binds a new renderbuffer once, so that it is an object
  that a page can attach before `renderbufferStorage`.
- The check of the arrays on macOS (above).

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
- GLSL ES 1.00, reflection: Chrome lists the members of structs and the
  samplers after the other uniforms; swb lists every uniform in the order
  of the declarations (ADR 0061 section 4). A shader that uses
  `gl_DepthRange` has its three members among the active uniforms, without
  a location, in both browsers.
- A struct uniform whose two definitions differ: Chrome names the first
  member that differs (`Precisions of uniform 'u' member 'u.f' differ`),
  swb the uniform (`Types of uniform 'u' differ`). Both fail the link.
- A fragment shader that only reads `gl_FragColor` (`vec4 t =
  gl_FragColor;`) cannot draw in Chrome (`INVALID_OPERATION`); in swb the
  name counts as a use and the draw runs.
- With the GLSL ES 3.00 dialect (Linux): the two link differences of
  section 5 (precisions of a uniform that one stage does not use; a
  sampler element at a loop index as an argument of a user function, or
  of an array that is a member of a struct). Three recorded GLSL ES 1.00
  shaders have a GLSL ES 3.00 text with a form that a GLSL ES 3.00
  compiler need not take (§5.7 and §5.9: the sequence operator with
  arrays, `?:` with `void` operands); the emitter writes them as they
  are, and a driver that refuses them fails the link there.
- macOS: Apple's GLSL compiler runs the right operand of `&&` and `||`
  (software renderer) and both branches of `?:` (both renderers) always.
  A shader with a write or a call with an effect in such an operand gives
  a wrong picture. The emitter does not rewrite them into `if`
  statements.
- WebGL 1, extensions: Chrome 159 lists 39 extensions on this machine;
  swb has the 11 of section 6. The other 28 (float and half-float
  textures, compressed textures, `WEBGL_lose_context`,
  `WEBGL_debug_renderer_info`, `EXT_texture_filter_anisotropic` and
  others) belong to the general extension mechanism, which is not in
  this ADR. A page that needs one of them does not work yet.
- WebGL 1, the class string of an extension object is the name of the
  IDL interface (`[object OES_vertex_array_object]`); Chrome has its own
  names (`[object OESVertexArrayObject]`).
- WebGL 1, limits: 64 combined texture units (Chrome: 32, so
  `activeTexture(TEXTURE0 + 32)` is `INVALID_ENUM` there), 31 varying
  vectors (30), points up to 256 pixels on the software renderer and 64
  on the accelerated one (511), 6 draw buffers and color attachments
  with `WEBGL_draw_buffers` (8).
- WebGL 1, `texSubImage2D` from a canvas: Chrome takes a format or a type
  other than the image's (for example `RGB` onto an `RGBA` image); swb
  refuses it with `INVALID_OPERATION`, as both browsers do for an
  `ImageData`, an image and an array view.
- WebGL 1: Chrome has the member `texElementSubImage2D` (no
  specification has it); swb does not.
- A `vertexAttribPointer` call that fails: Chrome keeps the size and the
  type of the call in the attribute's state; swb keeps the state of the
  last good call.
- A WebGL 1 context and `#version 300 es`: Chrome's log has a second
  line (`syntax error`); swb's log ends at the first error (ADR 0061
  section 6). Chrome 159's logs have no NUL character at the end; swb's
  have one, as Chromium 148 had.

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
`essl1-compile-order`, `essl1-compile-order2`, `essl1-extra-compile`,
`essl1-extra-compile2`, `essl1-uniform-index` and `essl1-color-index`
(1,077 compiles in three contexts: every status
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

**WebGL 1 (step 3).** Probe cases (the numbers are the answers of one
run; Chrome's answers are in
`crates/web/tests/webgl/chrome159-webgl1.json`). swb gives the same
answers on both renderers but for the largest point size.

| Case | What | swb against Chrome |
|---|---|---|
| `webgl1-context` | the three context ids, the interface, its members and constants | equal but for Chrome's 28 other extensions and `texElementSubImage2D` |
| `webgl1-parameters` | 146 answers of `getParameter` | equal but for 5 limits and the word `swb` in the two version strings |
| `webgl1-enums` | 218 calls, each value of each enumeration | equal but for 3 (texture unit 32; the state after a refused `vertexAttribPointer`) |
| `webgl1-teximage` | 40 `texImage2D` calls | equal |
| `webgl1-textures` | 64 texture calls | equal but for 1 (`texSubImage2D` from a canvas) |
| `webgl1-framebuffers` | 157 steps of attachments and statuses | equal |
| `webgl1-npot` | 24 steps and draws with sides that are no powers of two | equal, the pixels too |
| `webgl1-extensions` | 220 steps of the 11 extensions | equal but for 15 class strings, 3 answers with the number of draw buffers, 1 log |
| `webgl1-draws` | 529 steps: indices, arrays, instances, shaders, uploads | equal but for 13 logs after their first line and 144 `texSubImage2D` calls from a canvas |
| `webgl1-late-extensions` | 35 shaders with a late `#extension`, in both versions | every status equal; the logs equal up to the first error |

The Khronos pages in WebGL 1 mode (the default of the pages). swb has no
synchronous `XMLHttpRequest`, and 13 of these pages read a file with one.
The column "with the files" is a run in which a test script gave such a
page the files that it asked for (measurement only: the script is not in
the repository).

| Directory | Pages | Chrome 159 | swb | swb with the files |
|---|---|---|---|---|
| `conformance/attribs` | 16 | 16 | 16 | 16 |
| `conformance/buffers` | 13 | 13 | 9 | 13 |
| `conformance/context` | 21 | 21 | 18 | 19 |
| `conformance/programs` | 12 | 12 | 11 | 12 |
| `conformance/renderbuffers` | 7 | 7 | 7 | 7 |
| `conformance/rendering` | 44 | 44 | 38 | 40 |
| `conformance/state` | 9 | 9 | 8 | 9 |
| `conformance/textures/misc` | 60 | 60 | 47 | 48 |
| `conformance/uniforms` | 30 | 30 | 26 | 28 |
| the nine | 212 | 212 | 180 | 192 |
| `conformance/glsl` | 316 | 315 | 312 | 313 |

A page counts when it says `TEST COMPLETE` and has no `FAIL` line. A page
that ends early without a `FAIL` line counts too: 11 of swb's pages of
the nine directories have fewer checks than in Chrome, because they skip
the part that needs `WEBGL_lose_context` (4 pages), a float or compressed
texture extension (2) or a source of textures that swb does not have
(4: `ImageBitmap`, `ImageDecoder` and others), or because they are
slower than the wait of the run (`multisample-corruption`).

The 20 pages of the nine directories that fail with the files, by cause
(docs/roadmap.md has a line for each; none is a rule of this ADR):

- sources of textures and their unpack rules, 11 pages of
  `textures/misc`: videos (5), `texture-upload-size`, `gl-teximage`, an
  SVG image, an `OffscreenCanvas`, and `UNPACK_PREMULTIPLY_ALPHA_WEBGL`
  and `UNPACK_FLIP_Y_WEBGL` with the 16-bit types (2);
- rules of both versions, 4 pages (they fail with `?webglVersion=2`
  too): a cube map with a missing face as an attachment
  (`cube-incomplete-fbo`), a feedback loop with a texture that is not
  complete (`rendering-sampling-feedback-loop`), a new context after many
  dropped ones (`OUT_OF_MEMORY`, `context-creation-and-destruction`), a
  canvas without premultiplied alpha (`premultiplyalpha-test`);
- Apple's software renderer, 4 pages that pass on the accelerated
  renderer: `gl-scissor-test`, `clipping-wide-points`,
  `rendering-stencil-large-viewport`, `uniform-default-values` (its
  `samplerCube` cases);
- `out-of-bounds-uniform-array-access` does not end in the debug build
  (script time).

The 3 pages of `conformance/glsl` that fail with the files: the page that
fails in Chrome too (`shader-with-double-underscore`) and the 2 pages of
Apple's `&&`, `||` and `?:` defect. A first run of these directories
showed six more faults, which step 3 fixed: a late `#extension`
directive that disables, names of 257 characters, `blendColor` without
clamping, the color bits of a framebuffer, a renderbuffer attached
before its storage, `texSubImage2D` with another type than the image's.

The directories of steps 1 and 2 again with the code of step 3, with the
files: `conformance2/buffers` 6 of 13 and `conformance2/uniforms` 9 of 9
(as before), `conformance2/glsl3` 54 of 60 (`attrib-location-length-limits`
passes with its file), `conformance/glsl` with `?webglVersion=2` 307 of
310 (Chrome: 309; the two pages that ask for a WebGL 1 context pass now).

Target pages (headless, both renderers): <https://get.webgl.org/> says
"Your browser supports WebGL" and draws its cube;
<https://webglsamples.org/blob/blob.html> draws;
<https://webglsamples.org/aquarium/aquarium.html> draws with its WebGL 2
path, and with its WebGL 1 path when a test script hides `webgl2` (24
shaders, 60 frames in a second on the accelerated renderer).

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
- Pages that ask for `webgl` or `experimental-webgl` get a context. They
  get the limits of the WebGL 2 context and 11 extensions; a page that
  needs float textures, compressed textures or `WEBGL_lose_context`
  waits for the general extension mechanism.
- On macOS a draw that reads past an array is `INVALID_OPERATION` at the
  call, in both versions (before: an error after the call, from the GPU
  process). The GPU process keeps its own check; the browser's check
  costs one pass over the enabled arrays for each draw.
- A draw of a WebGL 1 context with a texture that WebGL 1 does not
  sample costs two records before and two after it for each such
  texture.
- The Linux paths of step 3 were not compiled or run: the
  `PrimitiveRestart` record in `gl-ffi/src/vertex.rs`
  (`GL_PRIMITIVE_RESTART_FIXED_INDEX`), and the browser without the
  array check (docs/port-differences.md).
