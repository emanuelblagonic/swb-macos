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
4 are the uniform blocks (step 1). The sections for GLSL ES 1.00 and for
WebGL 1 come with their steps.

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
in the backlog (docs/roadmap.md, "WebGL").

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
