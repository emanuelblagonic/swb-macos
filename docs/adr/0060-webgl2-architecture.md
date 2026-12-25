# ADR 0060: WebGL2 architecture

- Status: accepted (M23 step 3). Amended by M23 steps 5a1 to 5a4b and
  5b1 to 5b3 (sections 12 to 20), and by ADR 0183 section 3 (a channel
  for each worker that uses WebGL, one blame count for a page and its
  workers, limits of connected channels, 4 contexts for a worker).
- Date: 2026-12-21
- Records the owner's decisions of 2026-12-16, 2026-12-20 and 2026-12-21
  (`docs/ground-rules.md`): swb's own WebGL layer and shader checker (no
  `mozangle`, no code from Chromium or ANGLE); only the standard EGL and
  OpenGL ES interfaces, no code for a GPU or vendor; the driver runs in a
  separate GPU process, the commands and the frame image go through shared
  memory, there is no in-process thread version, and the tests start the
  GPU process too. The owner decided on 2026-12-21: the GPU process is the
  `swb` binary with a hidden argument (section 1); `VENDOR` and `RENDERER`
  are Chromium's strings and `VERSION` and `SHADING_LANGUAGE_VERSION` have
  its form (section 10); GLSL ES 1.00 shaders and uniform blocks are not
  in M23 (section 10, ADR 0061); step 5 splits into 5a and 5b (section
  10). Extends ADR 0028 (bindings), ADR 0047 section 4 (the
  rules of an `unsafe` crate) and ADR 0051 section 6 (the canvas image in
  rendering). The shader checker is ADR 0061.

## Context

Target 16 (the voxel game "Sunvale") draws its world with WebGL 2. The M23
plan (`docs/milestone-records.md`, "M23 plan") lists nine works items; this ADR decides the
design that steps 4 (checker) and 5 (context) implement.

What steps 1 and 2 measured (`docs/milestone-records.md`, "M23 step 1:
results" and "M23 step 2: results"; `docs/testing.md` "Probe the voxel game (M23 step 1)" and
"Renderers and times of the voxel game (M23 step 1b)"; the experiment's
notes `docs/m23-webgl-experiment.md` on the branch
`m23-webgl-experiment`, 3020ad22):

- A frame in play makes about 450 WebGL calls with 48 indexed draws and
  uploads 150 to 245 KB. The first frame uploads 12.1 MB. The page uses
  41 methods (`crates/engine/tests/data/voxel-game.json`). It has no
  synchronous call after the load: no `readPixels`, `getError` or query
  in a frame.
- The experiment ran the page with real WebGL through own EGL and OpenGL
  ES declarations (`swb-gl-ffi`, `libloading`). On both drivers of the
  development machine (the NVIDIA GPU, and Mesa's llvmpipe) the WebGL
  canvas was bit for bit Chromium's on the same driver in all 10 views.
- Mesa's `eglInitialize` of a hardware device crashed the process with
  `LIBGL_ALWAYS_SOFTWARE=1`. An endless shader on llvmpipe blocks
  `glFinish`, `glReadPixels`, `eglDestroyContext` and every other context
  of the process; a fence wait with a timeout returns; only the end of
  the process stops the shader.
- Cost per frame of a separate process against a GL thread, GPU, 1280 x
  720: 0.95 ms with the frame through a pipe; 0.057 ms with the frame in
  shared memory; 0.011 ms with the commands in shared memory too.
- Both drivers give EGL 1.5, OpenGL ES 3.2, robust buffer access
  (`GL_CONTEXT_ROBUST_ACCESS` 1) and the reset strategy
  `LOSE_CONTEXT_ON_RESET`.

Chromium 148 was measured for this ADR with `tools/probes/webgl-design.json`
(20 cases; `--webgl swiftshader` and `--webgl llvmpipe`, the latter with
glvnd limited to Mesa's vendor file). The facts this ADR uses:

- A page holds at most 16 WebGL contexts. With 40 made in one task, the 24
  oldest are lost; each gets `webglcontextlost` (cancelable, `statusMessage`
  "").
- `getError` keeps one flag per error code: after `INVALID_ENUM`,
  `INVALID_ENUM`, `INVALID_VALUE` it returns `INVALID_ENUM`, then
  `INVALID_VALUE`, then `NO_ERROR`. A failed compile or link sets no error.
- `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` is 0. A fence made and waited for in one
  task (even after `finish()`) gives `TIMEOUT_EXPIRED` and `UNSIGNALED`;
  in a later task `CONDITION_SATISFIED` and `SIGNALED`. A query result is
  not available in its task and is in a later one.
- With `preserveDrawingBuffer: false`, `readPixels` after two animation
  frames reads (0, 0, 0, 0); with `true` it reads the drawn color. A canvas
  that is not in the document (`createElement('canvas')`, never appended)
  keeps the drawn color after two animation frames, for `readPixels` and
  for `drawImage` into a 2D canvas, also with `false`; the same canvas in
  the document is cleared (case `detached-canvas`; both renderers).
- After `WEBGL_lose_context.loseContext()`: `isContextLost()` is true at
  once, `getError` returns `CONTEXT_LOST_WEBGL` once and then `NO_ERROR`,
  `getParameter`, `getShaderParameter` and `getContextAttributes` return
  `null`, `createBuffer` returns an object, `getAttribLocation` -1,
  `checkFramebufferStatus` `FRAMEBUFFER_UNSUPPORTED`. The event comes in a
  later task. After `restoreContext()`, `webglcontextrestored` fires, the
  error state is clear and an old buffer is no longer a buffer.
- `getContext('2d')` on a WebGL 2 canvas and `getContext('webgl2')` on a
  2D canvas return `null`; `getContext('webgl')` after `'webgl2'` returns
  `null`; a second `getContext('webgl2')` returns the same object.
- A canvas of 0 x 0 gives a 1 x 1 drawing buffer. A side over
  `MAX_VIEWPORT_DIMS` is clamped to it (8193 x 100 gives 8192 x 100 on
  SwiftShader, 8193 x 100 on llvmpipe). A context made at 8192 x 8192
  fails (`webglcontextcreationerror`, "Failed to create
  WebGL2RenderingContext."); a 64 x 64 context resized to 8192 x 8192 on
  llvmpipe gets 5760 x 5760.
- `drawElements` that reads indices past the end of the element array
  buffer gives `INVALID_OPERATION`. Indices that point past the end of the
  vertex buffers, and `drawArrays(TRIANGLES, 1, 2147483647)` with a buffer
  of 3 vertices, give no error (Chromium relies on robust access).
- Chromium reports the limits of the driver, partly capped: on llvmpipe
  `MAX_TEXTURE_SIZE` 16384, 1024 uniform vectors (the driver has 4096),
  `MAX_ELEMENT_INDEX` 4294967295; on SwiftShader 8192, 4096 and
  1073741823. Table in section 6.
- `getSupportedExtensions()` lists 29 (SwiftShader) and 32 (llvmpipe)
  extensions. The prototype of `WebGL2RenderingContext` has 227 methods.

Specifications: WebGL 1.0
(<https://registry.khronos.org/webgl/specs/latest/1.0/>), WebGL 2.0
(<https://registry.khronos.org/webgl/specs/latest/2.0/>), OpenGL ES 3.0.6
(<https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>), EGL
1.5 (<https://registry.khronos.org/EGL/specs/eglspec.1.5.pdf>),
`KHR_robustness`
(<https://registry.khronos.org/OpenGL/extensions/KHR/KHR_robustness.txt>),
`KHR_robust_buffer_access_behavior`
(<https://registry.khronos.org/OpenGL/extensions/KHR/KHR_robust_buffer_access_behavior.txt>).
Below, "WebGL 1 §6.6" means section 6.6 of the WebGL 1.0 specification;
WebGL 2 inherits the WebGL 1 rules that it does not change.

## Decision

### 1. The GPU process

**Binary.** The GPU process is the `swb` binary itself, started with a
hidden argument: `swb --gpu-process --ipc-fd N`. Owner's decision,
2026-12-21. The owner compared the three big browsers: Chrome and Firefox
on Linux start their child processes from their own binary with an
argument (`--type=gpu-process`, `-contentproc`); Safari, and both others
on macOS, use separate helper executables; all three use one GPU process
per browser. swb follows the Linux layout: one file to ship and to find.

- **Entry.** `main` of `swb` looks for `--gpu-process` first, before any
  other start-up (no logger of the GUI, no engine, no network, no window
  system). It calls `swb_gpu::run(ipc_fd)` and exits with its status. The
  library crate keeps the name `swb-gpu` (`crates/gpu`, section 9): it
  holds the GPU process and has no binary. The argument is not in `--help`.
  Only the browser builds the command line, so no page can reach it.
- **Builds.** Only a build with the Cargo feature `webgl` has the entry. A
  default build that gets `--gpu-process` prints "swb: this build has no
  WebGL (no GPU process)" on stderr and exits with status 2.
- **Finding the binary.** The browser uses `std::env::current_exe()`;
  the environment variable `SWB_GPU_BINARY` overrides it. A test binary
  runs from `target/<profile>/deps/`, so the test helper
  (`GpuHost::for_tests`, section 11) looks in this order: `SWB_GPU_BINARY`;
  `swb` in the parent of the test binary's directory (`target/<profile>/`);
  for the tests of the crate `swb`, `env!("CARGO_BIN_EXE_swb")`. The `just`
  recipes of the WebGL tests build `swb` with `--features webgl` in the
  test profile first (section 11).
- **A wrong binary is found at once.** The first message is `Hello` with
  the protocol version and a build id (a hash of the sources of `swb-gpu`,
  `swb-gpu-ipc` and `swb-gl-ffi`, made by a build script of `swb-gpu-ipc`
  with `rerun-if-changed`). `GpuHost` compares the answer with its own.
  A missing file, a default-feature `swb` (it exits before `Hello`; the
  host reports the exit status and that the binary may lack the feature)
  and a stale `swb` (a different build id) each give an error that names
  the path and the cause. In the browser, the error turns WebGL off for
  the session with a `warn!` (section 5). In a test, `for_tests` panics
  with that message: no test skips silently.
- Rejected: a separate binary `swb-gpu` (a smaller process and quicker
  test builds, but two files to ship and to find). Rejected: `fork` without
  `exec` (not safe in a process with threads).

**When.** At the first `getContext('webgl2')` of the browser process, not
at the start of the browser. The page's thread waits for the start and the
first display (measured 65 to 92 ms on the GPU, 19 to 27 ms on llvmpipe,
once per session; inside the 4 s start budget of works item 2).

**How many.** One GPU process per `GpuHost`. The `swb` binary makes one
`GpuHost` per browser process and gives it to every page (as it gives the
fetcher). A `Page` without a `GpuHost` has no WebGL: `getContext('webgl2')`
returns `null`. Tests make their own `GpuHost` when they need one, so a
hostile test does not share a GPU process with other tests. Each page has
its own channel to the GPU process (section 2).
Reasons: one display open per session; the GUI shows one page; an endless
shader of one page then loses the contexts of the other pages of the same
`GpuHost` too, which section 5 handles. Rejected: a GPU process per page
(a display open and a process per page, for isolation that the GUI does
not need).

**Environment.** The GPU process inherits the browser's environment
(`__EGL_VENDOR_LIBRARY_FILENAMES`, `LIBGL_ALWAYS_SOFTWARE`,
`LP_NUM_THREADS`, `RUST_LOG`). `GpuHost::new` takes extra variables for
the child; the test helper (section 11) sets the EGL vendor file of Mesa
there, so that tests use llvmpipe and never the GPU.

**The display.** As in the experiment: the surfaceless platform first,
then the devices of `eglQueryDevicesEXT` in their order; the first display
on which an OpenGL ES 3.0 context with robust buffer access can be made
current without a surface wins. No vendor or device names in code.

**Threads.** The GPU process has an I/O thread (the sockets) and one GL
thread that runs the commands of all channels in the order in which their
flushes arrive. All contexts live on the GL thread.

**Exit.** The GPU process exits at once (`std::process::exit`, without
destroying contexts: the experiment showed that `eglDestroyContext` blocks
behind an endless shader and `exit` does not) when its control socket
reports end of file. The kernel closes the browser's socket end when the
browser exits or dies, also on `SIGKILL`; the browser's end has the
close-on-exec flag, so no other child of the browser holds it. The browser
also kills the child (`SIGKILL` by its PID) and reaps it when the
`GpuHost` drops. So no GPU process outlives its browser.

**Output.** stderr is inherited (drivers print there; Mesa prints "failed
to create dri2 screen" on a machine whose GPU has no Mesa driver). The GPU
process sets up its own logging in `swb_gpu::run` (`log` and `env_logger`,
with the prefix `swb-gpu`).

**Sandboxing** (seccomp, namespaces): not in M23. In M23 the GPU process
isolates faults (a driver crash, a hung shader), not a compromised GPU
process: its input is validated twice (the browser, then the GPU process)
and comes from swb, not from the page. A seccomp filter for a GPU driver
needs the driver's own `ioctl` list, which is code for a vendor (ground
rules 2026-12-20). Backlog item.

### 2. IPC

**Channels.** One Unix stream socket pair per GPU process for control (the
child's end is the `--ipc-fd` descriptor: the browser clears its
close-on-exec flag just before the spawn and closes it in the parent
after), and one socket pair per page channel, whose child end goes to the
GPU process over the control socket with `SCM_RIGHTS`. Shared memory
descriptors travel the same way. `rustix` gives `sendmsg` with
descriptors, `memfd_create` and `fcntl` without `unsafe` (its features:
section 9).

**Shared memory.** `memfd` files that the browser makes, sizes, and seals
against shrinking (`F_SEAL_SHRINK`, `F_SEAL_GROW`) before it sends them;
the GPU process checks the seals and the size (`fstat`) before it maps a
file, so no access can fault with `SIGBUS`. A new size is a new file.

| Area | Per | Size | Use |
|---|---|---|---|
| Command buffers | channel | 2 x 1 MiB | The recorded calls; the browser fills one while the GPU process reads the other. A full buffer is flushed at once. The voxel page's largest frame (1,496 calls, frame 1) needs about 0.7 MiB. |
| Transfer area | channel | on demand: the next power of two of the need, at least 1 MiB, at most 64 MiB; released after 10 s without use | Upload data over 64 KiB (`bufferData`, `bufferSubData`, `tex*Image*`). An upload over 64 MiB goes in parts of 64 MiB, with a wait for the GPU process between parts. Data up to 64 KiB goes into the command buffer. |
| Read area | channel | as the transfer area | The results of `readPixels`, `getBufferSubData` and of a canvas read (`toDataURL`, `drawImage`, texture upload from a WebGL canvas). |
| Frame image | context | width x height x 4 of the drawing buffer | The presented frame (section 4). A resize sends a new file. |

**Access.** The browser has no `unsafe` code: it never maps a file. It
writes and reads the files with `FileExt::write_at` and `read_at` (one
system call and one copy, as a copy into a mapping). The GPU process maps
the files through `swb-gl-ffi` (`SharedMemory`), whose API copies bytes in
and out with raw pointers and gives the driver pointers into the mapping
(`glReadPixels` writes the frame directly into it; `glBufferData` reads
from it). It never makes a Rust reference (`&[u8]`) to shared memory,
because the other process can change the bytes at any time.

**Messages** on a socket: a header of 8 bytes (kind `u32`, length `u32`,
little endian) and a payload of at most 64 KiB; anything larger is in
shared memory. Browser to GPU process: `Hello` (protocol version), `Open`
(a new channel), `CreateContext` (context id, attributes, size, frame
image file), `Resize`, `DestroyContext`, `Flush` (buffer index, length,
sequence number), `Present` (context, sequence), `Read` (what to read,
where), `NewArea` (transfer or read area file). GPU process to browser:
`Ready` (renderer strings, limits, robust access), `ContextCreated` (ok or
the reason), `Consumed` (a command buffer is free again), `Completed`
(the GPU finished the commands of a flush: its fence signaled),
`Presented`, `ReadDone`, `Errors` (context, error codes), `ProgramFailed`
(context, program, the driver's logs), `ContextLost` (context, reason).

**The GPU process trusts nothing it reads.** It copies each command record
from the shared buffer into private memory once and validates the copy:
every length against the record and the area, every offset and range
against the size of the file that it checked itself, every id against its
tables, every enum against the values that the protocol allows. A bad
record ends the context it names (`ContextLost`); a bad frame on a socket
ends the channel; neither can cause undefined behaviour, because all GL
calls go through the safe layer of `swb-gl-ffi` (section 8), which checks
the lengths that the driver reads or writes. The browser does not trust
the GPU process either: it reads a frame image with the size that it
recorded, not with a size from a message, and treats a malformed message
as a crash (section 5).

### 3. The command protocol and the sync points

**Ids.** The browser gives each WebGL object a `u32` id per context
(buffer, texture, framebuffer, renderbuffer, shader, program, query,
sampler, sync, vertex array), counted up and never reused while the
context lives. The `create*` call records a create command and returns at
once; the GPU process maps the id to the driver's name when it runs the
command. If the driver cannot make the object, the GPU process reports
`OUT_OF_MEMORY` (section 6).

**Validation in the browser.** The context in `swb-web` implements the
WebGL 2 rules (the argument checks of WebGL 2 §4.7 and of the OpenGL ES
3.0.6 commands, WebGL 2 §6 and WebGL 1 §6) on a shadow of the state that
the rules need: bindings, enable flags, pixel store parameters, the
vertex array objects and their attributes, the type and size of each
buffer, the levels, formats and sizes of each texture, the attachments of
each framebuffer, the program in use with its reflection (ADR 0061), the
error flags. Only a call that passes is recorded. Framebuffer
completeness (`checkFramebufferStatus` and the checks of draws) is
computed in the browser from the shadow by OpenGL ES 3.0.6 §4.4.4 and the
WebGL rules (WebGL 1 §6.8, WebGL 2 §6.27 and §6.34).

**Flushes.** The browser sends a `Flush` at the end of each task that
recorded commands, at each sync point, and when a command buffer is full.
The voxel page records commands only in its animation frame callback: one
flush per frame. At most two flushes wait for `Completed`; a third waits
for the oldest (back pressure, bounded by the watchdog of section 5). A
flush costs one message: 0.01 ms in the experiment.

**Sync points** (the page's thread waits for a reply):

| Call | Why it waits |
|---|---|
| `getContext('webgl2')` | the first one starts the GPU process; each one waits for `ContextCreated` (0.6 to 7 ms measured) so that a failure gives `null` as in Chromium |
| `readPixels` into an `ArrayBufferView` | the pixels |
| `getBufferSubData` | the bytes (WebGL 2 §4.7.3 says that it blocks) |
| a read of the canvas: `toDataURL`, `toBlob`, `drawImage` of the WebGL canvas into a 2D canvas, `tex*Image*` from a WebGL canvas | the drawing buffer |
| an upload over 64 MiB | the transfer area between parts |

**Calls answered without a round trip:**

- `getError`: the browser's error flags, one flag per code. OpenGL ES
  3.0.6 §2.5 returns the codes of several flags "in unspecified order", so
  swb chooses: lowest code first. The measured case (`INVALID_ENUM`, then
  `INVALID_VALUE`) cannot tell this from the order of the calls. The GPU
  process reports errors that the driver raises after a command that the
  browser let through
  (`OUT_OF_MEMORY`, or a gap in the browser's validation) in `Errors`;
  the browser adds them to the flags when it handles the message, between
  tasks. Any driver error other than `OUT_OF_MEMORY` is a bug in swb: the
  GPU process logs it with the command (`warn!`).
- `getShaderParameter(COMPILE_STATUS)` and `getShaderInfoLog`: the
  checker's result (ADR 0061 section 6). `compileShader` runs the checker
  at once, in the browser.
- `getProgramParameter(LINK_STATUS)` and `getProgramInfoLog`: the
  checker's link (ADR 0061 section 4). If the driver later rejects
  shaders or a program that the checker accepted, the GPU process sends
  `ProgramFailed` with the driver's logs. The browser logs a `warn!` with
  both logs, and from the next task on the program counts as not linked:
  `LINK_STATUS` is false, the info log is "swb: the driver rejected the
  program" and a draw with it gives `INVALID_OPERATION` (WebGL 1 §6.43).
  This is a bug in the checker's output; the tests of ADR 0061 section 8
  compile every accepted conformance shader on llvmpipe to find such bugs.
  Rejected: waiting for the driver's link status (Chromium on EGL does,
  measured: +215 ms at the voxel page's load).
- Attribute locations: decided by the checker at link (ADR 0061 section
  4): `bindAttribLocation` before the link, then `layout(location)`, then
  the free locations in declaration order. The emitted shaders carry an
  explicit `layout(location = N)` on every vertex input, so the driver
  agrees. `getAttribLocation` answers from the link result.
- Uniform locations: a `WebGLUniformLocation` holds (program id, link
  number, uniform index, array element) in the browser; a new object at
  each `getUniformLocation`, as measured. The GPU process resolves each
  active uniform element of the emitted names with `glGetUniformLocation`
  once after its link, and maps (uniform index, element) to the driver's
  location for `uniform*` commands. `getActiveUniform`, `getActiveAttrib`,
  `getUniformLocation`, `getAttribLocation` and `getFragDataLocation`
  answer from the checker's reflection. `getUniform` answers from a shadow
  of the uniform values that the browser keeps per program.
- `getParameter`, `getShaderPrecisionFormat`,
  `getInternalformatParameter`, `getContextAttributes`, `is*`,
  `getTexParameter`, `getBufferParameter`, `getVertexAttrib` and the
  other state queries: the shadow state and the limits (section 6).
- `fenceSync`, `clientWaitSync`, `getSyncParameter`, `getQueryParameter`:
  `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` is 0 (as measured in Chromium), so
  `clientWaitSync` never waits. Each flush ends with a fence in the GPU
  process; `Completed` reports it, with the results of the queries that
  ended in that flush. The browser applies these reports only between
  tasks, so a sync object or query never completes in the task that made
  it (WebGL 2 §6.23 and §6.39; Chromium measured). In virtual time the
  browser waits at the end of such a task for the `Completed` of its flush
  before it starts the next task, so a test sees the same order on every
  run.
- `finish()`: a flush, no wait. Nothing that a page can observe changes
  (measured: a fence is not signaled in the task even after `finish()`).
- `isContextLost`: the context's flag.

So the page's script of the voxel game makes no synchronous call per
frame: per frame it records about 450 commands and flushes once. The
engine's render, not the script, asks for the frame image and waits for it
(section 4). At its load the script waits for the GPU process's start and
for the context; compile and link do not wait.

### 4. The frame

**The drawing buffer** is a framebuffer object in the GPU process, by
WebGL 1 §2.2 and the context creation parameters (WebGL 1 §5.2; WebGL 2
§3.2: in WebGL 2 `depth`, `stencil` and `antialias` must be obeyed):

| Attribute | Buffer |
|---|---|
| `alpha: true` / `false` | color renderbuffer `RGBA8` / `RGB8` (reads give alpha 1, as the experiment found) |
| `depth: true`, `stencil: false` | `DEPTH_COMPONENT24` |
| `depth: false`, `stencil: true` | `STENCIL_INDEX8` |
| both | `DEPTH24_STENCIL8` |
| `antialias: true` (the default) | the same formats with 4 samples (`min(4, MAX_SAMPLES)`), a single-sample resolve target of the color format, and the present blits below, before each present and each read |
| `antialias: false` | single-sample, no resolve target |

`antialias: true` is in M23: it is the default, WebGL 2 requires it, and it
costs one multisample renderbuffer per buffer and one resolve blit per
frame. `getContextAttributes` gives the actual parameters (as Chromium:
the requested values plus the defaults; `desynchronized`,
`failIfMajorPerformanceCaveat`, `powerPreference` and `xrCompatible` as
requested and ignored).

**Size.** The canvas's `width` and `height`, with 0 as 1 (WebGL 1 §2.2);
each side clamped to `MAX_VIEWPORT_DIMS`; then, if the area is over 2^25
pixels (128 MiB of RGBA), both sides scaled down by the same factor
(rounded down); then the memory rule below. Creation does not fail for
the size: the specification asks for a smaller buffer. Chromium fails a
context made at 8192 x 8192 and gives 5760 x 5760 (33.2 M pixels, a little
under 2^25 = 33.6 M) for a resize on llvmpipe; swb departs from the first
and is close to the second.

**Memory rule.** The drawing buffer costs, per pixel, 4 bytes for each
buffer: the color buffer and the depth or stencil buffer, each times the
number of samples S (one for each attribute that is on), the resolve target
(only with `antialias`), the present target, and the frame image file.
At 2^25 pixels with `antialias` (S = 4), depth and color that is 512 MiB +
512 MiB + 128 MiB + 128 MiB + 128 MiB = 1.4 GiB, more than the 1 GiB limit
of a page (section 6). So the size is chosen so that all of these buffers
fit the page's remaining budget and the host's: when the cost of the
size from the rules above is over the smaller remaining budget, both
sides are scaled down by the square root of the ratio (rounded down,
at least 1). The buffers that the context already has (a resize) count as
free for this computation. If even 1 x 1 does not fit (the budget has
fewer bytes left than the cost of 1 x 1, at most 44), `getContext`
returns `null` and fires `webglcontextcreationerror`; a resize in that
case cannot happen, because
its own old buffer is free for the computation. `drawingBufferWidth` and
`drawingBufferHeight` report the size that was chosen.

**Present.** When the engine renders a frame
(`DocumentState::sync_canvas_images`, ADR 0051 section 6), each connected
canvas whose context drew since the last present (WebGL 1 §2.2: context
creation, a resize, or a draw call while the drawing buffer is bound)
gets its image:

1. At the start of the render the browser flushes and sends `Present`.
2. The GPU process copies the color buffer into a single-sample `RGBA8`
   present target, flipped vertically, then `glReadPixels` the present
   target directly into the context's frame image file (top row first,
   premultiplied as drawn). The copy depends on `antialias`. OpenGL ES
   3.0.6 §4.3.3: when the read framebuffer is multisampled, the source and
   destination rectangles must be the same and the formats must match, so
   a resolve cannot flip. With `antialias`: a resolve blit from the
   multisample buffer into the resolve target (the same format, the same
   rectangle), then a flipped blit from the resolve target into the
   present target. Without it: one flipped blit from the drawing buffer
   into the present target. The last blit also makes the alpha of an
   `RGB8` buffer 1.
3. With `preserveDrawingBuffer: false` the GPU process then clears the
   drawing buffer's color, depth and stencil to (0, 0, 0, 0), 1 and 0
   (WebGL 1 §2.2 and §5.2), and restores the page's clear values, masks
   and scissor, which it knows from the commands. It answers `Presented`.
4. The render, while it builds the rest of the frame (style, layout,
   display list), waits for `Presented` only when it needs the canvas image,
   then reads the frame file with one `read_at` into the canvas bitmap.
   With `premultipliedAlpha: false` it multiplies the colors by alpha in
   the same pass (the bitmap
   is premultiplied, ADR 0051 section 3); with `alpha: false` the bitmap
   is opaque.

The canvas bitmap and its snapshot are then used as for Canvas 2D (ADR
0051 section 6): the display list does not change, the canvas's box is
the damage. The hook is the experiment's `swb_canvas::FrameSource`, split
into `request` (step 1) and `fill` (step 4).

Read back: direct `glReadPixels`, chosen with the step 2 numbers: in the
GPU process it costs 0.01 to 0.06 ms more than in a thread, and the read
overlaps with the browser's own work of the frame (style, layout and
raster: 7 ms on the voxel page). Rejected: the asynchronous pixel buffer
read (0.3 ms instead of 0.66 ms on the GPU, no gain on llvmpipe), which
shows each frame one frame late and needs a second buffer to keep the
`preserveDrawingBuffer: false` clear at the right time.

**Who waits.** The page's script never waits for a present. The engine's
render (`sync_canvas_images`) waits for `Presented` in each frame that has
a WebGL canvas to present; the wait overlaps with the rest of the frame's
work (step 1 sends `Present` first). It does not show an old image when the
GPU is late, so screenshots and virtual-time tests are the same on every
run. In the GUI the page runs on the main thread (`docs/architecture.md`,
the GUI shell), so a shader that does not end freezes the window for at
most the deadline of section 5, as a long script task does (ADR 0028
section 16); then the context is lost and the window goes on, and the
blame limit of section 5 bounds the repeats. Backlog: an asynchronous
present in the GUI (show the previous image when the GPU process is late).

**A canvas that is not in the document** is never composited: the render
visits only connected canvases, so no present happens and the buffer is
never cleared. Chromium, measured: a detached canvas with
`preserveDrawingBuffer: false` still gives the drawn color to `readPixels`
and to `drawImage` into a 2D canvas after two animation frames, and the
attached one is cleared. The rule follows WebGL 1 §2.2 (the buffer is
cleared after it is presented to the compositor): swb clears the buffer
at a present only. A canvas that is inserted into the document later is
presented, and then cleared, at the next render. (Not measured: a
connected canvas that is not painted, for example `display: none`; swb
treats it as connected.)

**Resize.** Setting `width` or `height` of the canvas records `Resize`
with a new frame file; the drawing buffer is cleared to the defaults
(WebGL 1 §2.2); `drawingBufferWidth` and `drawingBufferHeight` change at
once (the browser computes the size); the viewport does not change (WebGL
1 §2.3).

**Other contexts on the same canvas**, as measured in Chromium:
`getContext('2d')` on a canvas with a WebGL 2 context and
`getContext('webgl2')` on a canvas with a 2D context return `null`; a
second `getContext('webgl2')` returns the same object; `getContext('webgl')`
and `'experimental-webgl'` return `null` (section 10).

**Reads of the canvas** (`toDataURL`, `drawImage` of the WebGL canvas,
texture upload from it): a sync point that reads the current drawing
buffer (resolved) into the read area. After a present with
`preserveDrawingBuffer: false` the buffer is clear, so such a read in a
later task gives transparent black, as `readPixels` does in Chromium.

### 5. Context loss and the watchdog

**Deadline.** The browser expects `Consumed`, `Completed`, `Presented`,
`ReadDone` and `ContextCreated` within 5 s of the message that asks for
them (the same order as the 5 s limit of a script task, ADR 0028 section
16). Two clocks, both in the browser's I/O handling: a sync point waits at
most until the deadline; a flush, a fence or a present that is late
passes its deadline while the page runs on, and the browser notices it
when it next handles messages or waits. The GPU process cannot interrupt
the driver: a `glClientWaitSync` with a timeout returns, but the shader
goes on (step 2), so the deadline is in the browser and the remedy is the
end of the process. `GpuHost::new` takes the deadline.
`GpuHost::for_tests` uses 30 s, so that a test on a loaded machine does
not lose its process; only the hang tests
shorten it (section 11).

**What kills the GPU process:** a passed deadline, a malformed message
from it, or its exit (end of file on the control socket, or `waitpid`).
The browser sends `SIGKILL` to its PID (only its own child) and reaps it.

**Then** every context of every channel of that process is lost (WebGL 1
§5.15.2): the webgl context lost flag is set at once, the objects are
invalidated, and a task fires `webglcontextlost` (cancelable,
`statusMessage` "") at each canvas. Calls on a lost context return the
defaults of WebGL 1 §5.14 and the values that Chromium gives (Context,
above). If the page called `preventDefault`, the browser restores the
context (WebGL 1 §5.15.3: a new drawing buffer, cleared errors,
`webglcontextrestored`) on a new GPU process, which starts at the first
restore or the next `getContext`.

**Blame and limits.** The page whose channel had the late reply, or the
page whose commands were in a flush that had not completed when the
process crashed, is blamed. The other pages' contexts are lost and
restored too, without blame.

- A page that is blamed 3 times loses WebGL: its lost contexts are not
  restored, and `getContext('webgl2')` returns `null` and fires
  `webglcontextcreationerror` with Chromium's message "Failed to create
  WebGL2RenderingContext.". A new navigation starts with 0.
- After 5 ends of the GPU process in a browser session, or after a GPU
  process that does not reach `Ready` (no EGL library, no display with
  OpenGL ES 3.0 and robust access, a crash in `eglInitialize`), WebGL is
  off for the session, the same way for all pages. swb logs a `warn!`
  with the reason.

**The driver's own reset detection.** Contexts are made with the reset
strategy `LOSE_CONTEXT_ON_RESET` (`EGL_EXT_create_context_robustness`, or
EGL 1.5 §3.7.1 attributes). After each completed flush, and when a call
gives `CONTEXT_LOST` (KHR_robustness), the GPU process calls
`glGetGraphicsResetStatus`. On any status other than `NO_ERROR` it
reports all contexts lost and exits: a reset can affect every context of
the device (KHR_robustness, "Graphics Reset Recovery"), and a new process
gets a new display. `GUILTY_CONTEXT_RESET` blames the page of that
context; the other statuses blame no page.

**Other losses:** the context limit (section 6) loses the oldest context
of the page; it is not restored. The GPU process reports `OUT_OF_MEMORY`
from the driver as a loss of that context (its state is undefined after
the error). Tests make a context loss with `Page::lose_webgl_contexts()`
(no `WEBGL_lose_context` extension, section 10), which goes through the
same path as a killed process.

### 6. Limits and memory

**Limits that swb reports**: for each, the smaller of the driver's value
(from `Ready`) and swb's cap. The caps make the NVIDIA GPU and llvmpipe
report the same values. Measured values:

| `getParameter` | Chromium SwiftShader | Chromium llvmpipe | driver NVIDIA | driver llvmpipe | swb cap |
|---|---|---|---|---|---|
| `MAX_TEXTURE_SIZE`, `MAX_CUBE_MAP_TEXTURE_SIZE` | 8192, 16384 | 16384, 16384 | 32768, 32768 | 16384, 16384 | 16384 |
| `MAX_RENDERBUFFER_SIZE`, `MAX_VIEWPORT_DIMS` | 8192 | 16384 | 32768 | 16384 | 16384 |
| `MAX_3D_TEXTURE_SIZE`, `MAX_ARRAY_TEXTURE_LAYERS` | 2048, 2048 | 2048, 2048 | 16384, 2048 | 2048, 2048 | 2048, 2048 |
| `MAX_SAMPLES` | 4 | 4 | 8 | 4 | 4 |
| `MAX_ELEMENT_INDEX` | 2^30-1 | 2^32-1 | 2^32-1 | 2^31-1 | 2^30-1 |
| `MAX_VERTEX_UNIFORM_VECTORS`, `MAX_FRAGMENT_UNIFORM_VECTORS` | 4096 | 1024 | 1024 | 4096 | 1024 (components 4096) |
| `MAX_VARYING_VECTORS` | 31 | 32 | 31 | 32 | 31 (`MAX_VARYING_COMPONENTS` 124; `MAX_VERTEX_OUTPUT_COMPONENTS` and `MAX_FRAGMENT_INPUT_COMPONENTS` 128, as Chromium on both) |
| `MAX_VERTEX_ATTRIBS` | 16 | 16 | 16 | 16 | 16 |
| `MAX_TEXTURE_IMAGE_UNITS`, vertex, combined | 32, 32, 64 | 32, 32, 64 | 32, 32, 192 | 32, 32, 192 | 32, 32, 64 |
| `MAX_DRAW_BUFFERS`, `MAX_COLOR_ATTACHMENTS` | 6 | 8 | 8 | 8 | 6 |
| `MIN_PROGRAM_TEXEL_OFFSET`, `MAX_` | -8, 7 | -32, 31 | n.m. | n.m. | -8, 7 |
| `ALIASED_LINE_WIDTH_RANGE` | 1, 1 | 1, 255 | 1, 10 | 1, 255 | 1, 1 |
| `ALIASED_POINT_SIZE_RANGE` | 1, 1023 | 1, 256 | n.m. | n.m. | 1, 256 |
| `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` | 0 | 0 | | | 0 |

(n.m.: not measured.) The rule for a cap: the lower of Chromium's two
values (SwiftShader, llvmpipe), never below the OpenGL ES 3.0 minimum.
So a page never sees more than in Chromium, and the GPU and llvmpipe give
the same values. One exception: the texture, renderbuffer and viewport
sizes are 16384, Chromium's value on both EGL renderers, so that a page
that needs more than 8192 (SwiftShader's value) works. Step 5 adds the
other `getParameter` limits by the same rule from the probe case
`limits` of `tools/probes/webgl-design.json`. The uniform, varying,
texture unit and texel offset limits are also the limits of the checker
(ADR 0061 section 2).

**Memory.** The browser counts the bytes that each context allocates in
the driver, from the validated sizes: buffers (their size), textures (each
level: width x height x depth x the bytes per texel of the internal
format), renderbuffers (x samples) and the drawing buffer with all its
buffers (section 4, "Memory rule"). Limits: 1 GiB for all contexts of a
page, 2 GiB for a `GpuHost`. A call that would pass a limit does nothing
and sets `OUT_OF_MEMORY`; swb logs a `warn!` once per page. Freed objects
give their bytes back when the delete command is recorded, or, for a
buffer that a vertex array that is not bound still uses, when the last
such use ends (section 18). The shadow
copies that the browser keeps (the element array buffer copies of section 7,
the uniform value shadows) count against the same page limit. The voxel
page needs about 40 MiB (12 MB of meshes, the 16.8 MB depth texture, the
drawing buffer). An `OUT_OF_MEMORY` from the driver loses the context
(section 5).

**What the browser keeps per page** (not in the driver) has its own caps,
so that a page cannot make the browser itself grow without bound:

| What | Cap |
|---|---|
| Shader objects, program objects | 4,096 and 1,024 per context |
| Buffers, textures, renderbuffers, framebuffers, samplers, queries, sync objects, vertex arrays | 65,536 of each kind per context |
| Retained shader sources, the checker's emitted text and reflection (ADR 0061 section 5) | 64 MiB per page; a source is released when its shader is deleted and no program uses it |
| Driver logs of `ProgramFailed` | the GPU process cuts each log at 30 KiB, so that the message stays under its limit of 64 KiB (section 2) |

A `create*` past an object cap returns a new invalidated object, as a lost
context does, and sets `OUT_OF_MEMORY`; a `shaderSource` or `compileShader`
past the byte cap does nothing and sets `OUT_OF_MEMORY`. Each cap logs a
`warn!` once per page. The caps are far above any real page (the voxel page
has 2 programs and about 50 buffers and textures) and below what exhausts
the browser: the byte cap is the largest.

**Contexts.** At most 16 live contexts per page (Chromium, measured). A
page never makes the context of another page lost. Rule: when a page asks
for its 17th context, its own oldest context is lost (`webglcontextlost`,
not restored). When the `GpuHost` already has 32 live contexts, the asking
page loses its own oldest context if it has one, else the creation fails
(`null` and `webglcontextcreationerror`). So the pages that stay under 16
contexts are never affected by another page's contexts.

**Draws.** No limit on the count of a draw: Chromium has none (measured
with 2^31-1 vertices), and robust access keeps the reads in the buffers.
A draw that takes too long ends at the watchdog (section 5).

### 7. Robust buffer access

**Required.** The GPU process makes contexts with robust buffer access
(`EGL_CONTEXT_OPENGL_ROBUST_ACCESS`) and checks `GL_CONTEXT_ROBUST_ACCESS`;
a display without it is not taken (section 1), and without any such
display WebGL is off for the session. Both test drivers have it; OpenGL
ES 3.2 has it in core. With it, vertex fetches past the end of a buffer
read values from the buffer or zero (KHR_robust_buffer_access_behavior),
which WebGL 1 §6.6 allows, so swb, as Chromium, gives no error for them
(measured). Rejected: a second code path for drivers without robust
access (a per-draw check of every enabled attribute's range), which no
test machine could run.

**Index validation (needed with robust access too):**

- An indexed draw that reads indices past the end of the element array
  buffer: `INVALID_OPERATION`, nothing drawn (WebGL 1 §6.7; measured).
- An index above `MAX_ELEMENT_INDEX`: `INVALID_OPERATION` (WebGL 2 §6.6),
  except the primitive restart index (the maximum of the type), which
  WebGL 2 always enables (§6.18) and which is never range-checked.

The browser knows the index values: it keeps a copy of every element array
buffer's data. WebGL 2 §6.1 makes this possible: a buffer that was bound
to `ELEMENT_ARRAY_BUFFER` cannot be bound to another target that the GPU
writes (transform feedback, pixel pack), so its data comes only from
`bufferData`, `bufferSubData` and `copyBufferSubData` between element
array buffers, which the browser applies to its copy too. For each draw
the browser finds the largest index of the range (type, offset, count)
with a cache per buffer that a write clears. The copy counts against the
page's memory limit.

Shader array indices are a separate case: robust buffer access does not
cover arrays inside a shader; the checker clamps them (ADR 0061 section
5).

### 8. The `unsafe` crate `swb-gl-ffi`

The rules of ADR 0047 section 4 apply as for `swb-media-ffi`:

- Its own `[lints]` tables: a copy of the workspace tables with
  `unsafe_code = "allow"`, plus `unsafe_op_in_unsafe_fn`,
  `clippy::undocumented_unsafe_blocks`,
  `clippy::multiple_unsafe_ops_per_block` and
  `clippy::missing_safety_doc` denied; the test `lint_tables.rs` compares
  them with the workspace tables.
- Every `unsafe` block has a `// SAFETY:` comment and one unsafe
  operation. No raw pointer, handle or driver name is public. `GlContext`
  and `SharedMemory` are neither `Send` nor `Sync` except where a `SAFETY`
  comment explains it (the GL thread owns all contexts).
- **The safe layer checks** what the driver reads or writes: each slice
  has the length that the call needs for its size, format and type, with
  the pack and unpack parameters that the layer itself sets (the layer
  applies `UNPACK_ROW_LENGTH`, skips and alignment as values it checks);
  no call takes a client pointer for vertex or index data (a vertex array
  object is always bound, and the layer keeps a shadow of which attributes
  and element arrays have a buffer, so an offset is never read as a
  pointer); the pixel buffer targets are never bound (section 10), so a
  pixel transfer never reads an offset as a pointer; every pointer into a
  `SharedMemory` is checked against the mapping's size, which the layer
  checked against the file.
- **Declarations** are own `extern "C"` function pointer types, loaded at
  run time: `libEGL.so.1` through `libloading` (ISC, already in the tree),
  the EGL functions with `dlsym`, the OpenGL ES functions with
  `eglGetProcAddress` (EGL 1.5 §3.10). Nothing links at build time.
- **Declaration test.** A test compares each declared signature with an
  extract of the Khronos API registry, `egl.xml` and `gl.xml`
  (<https://github.com/KhronosGroup/EGL-Registry>,
  <https://github.com/KhronosGroup/OpenGL-Registry>; Apache-2.0, which
  ADR 0003 allows). The extract is committed
  (`crates/gl-ffi/tests/data/khronos-commands.txt`: the name, the return
  type and the parameter types of each command that swb declares, with
  the registry commit and the license notice at its top) and made by a
  tool in `tools/` from a pinned commit; tests never use the network.
  `THIRD_PARTY_NOTICES.md` and `docs/credits.md` name it. The test maps
  each C type to the Rust type of the declaration (`GLenum` to `u32`,
  `GLsizeiptr` to `isize`, pointers to `*const`/`*mut`, ...) and fails
  on any difference.
- **Display lifetime.** A display is never terminated: EGL gives the same
  handle for every `eglGetPlatformDisplay` of a device in a process, and
  `eglTerminate` would end every context on it (EGL 1.5 §3.2). The
  process's end frees it.
- **Current context.** One GL thread makes the context of each command
  current before it runs it (`eglMakeCurrent` without a surface) if
  another one is; a thread-local id avoids the call when it is already
  current. Nothing else in the GPU process makes contexts current.
- **Builds.** A `webgl` build of `swb` links `swb-gl-ffi` (through
  `swb-gpu`, section 9); a default build does not. The browser process of a
  `webgl` build holds the code but never opens a library or makes a
  context: only a process that was started with `--gpu-process` does
  (section 1). `cargo build --workspace` compiles the crate (it is a member)
  and opens no library.
- **Shared memory.** `SharedMemory` (memfd, `mmap` through `rustix`) is in
  this crate, because mapping is `unsafe`; section 2 gives its API.

### 9. Crates and the feature

| Crate | Holds | `unsafe` |
|---|---|---|
| `swb-gl-ffi` (`crates/gl-ffi`) | EGL and OpenGL ES loading and declarations, the safe `Display` and `GlContext`, `SharedMemory` | yes (section 8) |
| `swb-gpu-ipc` (`crates/gpu-ipc`) | the protocol: message and command encoding and decoding with checked lengths, ids, the limits table; the browser's side: `GpuHost` (start, environment, channels, the deadline, kills and restarts, the blame counts) and the shared files (`memfd`, `write_at`, `read_at`) | no |
| `swb-gpu` (`crates/gpu`) | the GPU process as a library: `run(ipc_fd)` (called by `main` of `swb` for `--gpu-process`, section 1), the I/O thread, the GL thread that decodes, validates again and runs the commands, the fences, the present; no binary | no |
| `swb-glsl` (`crates/glsl`) | the shader checker (ADR 0061) | no |
| `swb-web` | `webgl/`: `WebGL2RenderingContext` and the object interfaces, the WebGL validation and shadow state, the command recorder, the canvas hooks | no |
| `swb-engine` | the frame source and the present (section 4), the context loss tasks and events, `Page::lose_webgl_contexts`, the `GpuHost` of a page | no |

Dependencies: `swb-web` and `swb-engine` depend on `swb-gpu-ipc` and
`swb-glsl` only with the feature; `swb` depends on `swb-gpu` only with the
feature; `swb-gpu` depends on `swb-gpu-ipc` and `swb-gl-ffi`. `swb-glsl`
has no dependency. New crates in the tree: none (`libloading` and `rustix`
are there). **The features of `rustix`** (one list; `Cargo.toml` and
`Cargo.lock` checked 2026-12-21, rustix 1.1.5): the tree already enables
`std`, `process` and `time` (the workspace entry) and `net` (`swb-net`,
which gives `sendmsg` with descriptors). New: `fs` (`memfd_create`, the
seals, `fstat`) in `swb-gpu-ipc` and `swb-gl-ffi`, and `mm` (`mmap`) in
`swb-gl-ffi`. `fcntl_setfd` needs no feature; `write_at` and `read_at`
are `std`'s.

**The Cargo feature `webgl`** in `swb`, `swb-engine` and `swb-web`, off by
default; the owner decides at the end of M23 whether it is on by default
(works item 6). Without it: `getContext('webgl2')` returns `null`, and the
WebGL interfaces do not exist (as today).

**IDL feature gating** replaces the experiment's `hidden_global`. An
extended attribute `[SwbFeature=webgl]` on an interface (and on a partial
interface or a member, for later use) makes `swb-webidl` put
`#[cfg(feature = "webgl")]` on the generated module, its `mod` line, its
entry in the class table and its global name. The checked-in output is the
same for both builds, so the freshness test does not change. The WebGL IDL
(`crates/web/idl/webgl.idl`) comes from the Khronos specifications' IDL
under the Khronos license (MIT style: keep the notice), with the header of
ADR 0028 section 5; `docs/credits.md` and `THIRD_PARTY_NOTICES.md` name
it.

### 10. What works in M23

**All members of `WebGL2RenderingContext`** of the WebGL 2.0 IDL exist
(constants and methods, with the mixins `WebGLRenderingContextBase`,
`WebGL2RenderingContextBase` and the overloads), and the interfaces
`WebGLObject`, `WebGLBuffer`, `WebGLFramebuffer`, `WebGLProgram`,
`WebGLRenderbuffer`, `WebGLShader`, `WebGLTexture`, `WebGLUniformLocation`,
`WebGLActiveInfo`, `WebGLShaderPrecisionFormat`, `WebGLQuery`,
`WebGLSampler`, `WebGLSync`, `WebGLTransformFeedback`,
`WebGLVertexArrayObject` and `WebGLContextEvent`.

**Work in M23** (step 5 implements them with the validation of the
specifications). The list is larger than the voxel page needs. Step 5
splits at this rule: **5a** is the voxel page's calls (its 41 methods and
what they need to run, `docs/testing.md` "Probe the voxel game") with the
full validation of the specifications; **5b** is the rest of this list, and
it can move to the backlog after 5a when the owner decides so. Until 5b is
done, a member of the list that is not done follows the rule of "Not in
M23" below.

- The voxel page's 41 methods and their families: context attributes and
  state (`enable`, `disable`, blend, depth, stencil, cull, color mask,
  scissor, viewport, clear, `pixelStorei`, `hint`, `lineWidth`,
  `polygonOffset`, `sampleCoverage`), buffers (`bufferData`,
  `bufferSubData`, `copyBufferSubData`, `getBufferSubData`), textures
  (`texImage2D/3D`, `texSubImage2D/3D`, `texStorage2D/3D`,
  `copyTex(Sub)Image*`, `generateMipmap`, `texParameter*`; sources:
  `ArrayBufferView`, `ImageData`, `HTMLImageElement`, `HTMLCanvasElement`),
  framebuffers and renderbuffers (`framebufferTexture2D`,
  `framebufferTextureLayer`, `framebufferRenderbuffer`,
  `renderbufferStorage(Multisample)`, `blitFramebuffer`, `drawBuffers`,
  `readBuffer`, `invalidate(Sub)Framebuffer` as a no-op, which WebGL 2
  §6.29 allows, `clearBuffer*`), shaders and programs with the checker,
  uniforms and attributes (all `uniform*`, `vertexAttrib*`,
  `vertexAttribPointer`, `vertexAttribIPointer`, `vertexAttribDivisor`),
  draws (`drawArrays`, `drawElements`, `drawRangeElements`, the instanced
  forms), `readPixels` into an `ArrayBufferView`, vertex array objects,
  samplers, queries and sync objects (section 3), `getError`,
  `isContextLost`, `getContextAttributes`, `getSupportedExtensions`,
  `getExtension`.

**Not in M23** (each a backlog item; the owner confirmed GLSL ES 1.00 and
uniform blocks on 2026-12-21):

- Transform feedback (`createTransformFeedback` and the 9 other members),
  uniform buffer objects (`bindBufferBase`/`bindBufferRange` with
  `UNIFORM_BUFFER`, `getUniformBlockIndex`, `uniformBlockBinding`,
  `getActiveUniformBlock*`; the checker rejects uniform blocks, ADR 0061
  section 1), pixel buffer objects (`PIXEL_PACK_BUFFER`,
  `PIXEL_UNPACK_BUFFER`, and the forms of `readPixels`, `tex*Image*` and
  `compressedTex*` that take an offset into them), texture sources
  `HTMLVideoElement`, `ImageBitmap`, `VideoFrame` and `OffscreenCanvas`,
  `drawingBufferStorage`, `makeXRCompatible`.
- **The rule for a member that is not done:** it validates nothing,
  records nothing, logs a `warn!` once per context and member
  ("WebGL2RenderingContext.NAME is not supported by swb"), sets
  `INVALID_OPERATION`, and returns what the same call returns on a lost
  context: `null` for `any` and nullable results, 0, false, -1 for
  locations, a new invalidated object for `create*`.
  `makeXRCompatible` rejects its promise with `InvalidStateError`.
- Compressed textures: without extensions the specification itself makes
  `compressedTexImage*` give `INVALID_ENUM` and
  `COMPRESSED_TEXTURE_FORMATS` an empty list (WebGL 1 §6.19); swb does
  that, without a warning.

**Extensions:** `getSupportedExtensions()` returns an empty list,
`getExtension()` `null`, also for `WEBGL_lose_context`,
`WEBGL_debug_renderer_info` and `EXT_color_buffer_float`. Departure: WebGL
2 §6.43 requires one suite of compressed texture formats; Chromium lists
29 and 32 extensions. Backlog.

**Strings** (owner's decision, 2026-12-21): `VENDOR` "WebKit" and
`RENDERER` "WebKit WebGL", as Chromium gives (measured), which is
consistent with the Chrome user-agent string that swb sends (ADR 0030);
no driver names reach the page. `VERSION` "WebGL 2.0 (OpenGL ES 3.0 swb)"
and `SHADING_LANGUAGE_VERSION` "WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0
swb)": Chromium's form ("WebGL 2.0 (OpenGL ES 3.0 Chromium)") with swb in
the place of the vendor.

**WebGL 1** (`getContext('webgl')`, `'experimental-webgl'`): `null`, as in
a build without the feature; `WebGLRenderingContext` does not exist.
**GLSL ES 1.00 in a WebGL 2 context** (owner, 2026-12-21): a failed
compile with a log and a `warn!` (ADR 0061 section 1; Chromium compiles
them, measured).
**`OffscreenCanvas` and WebGL in workers:** `OffscreenCanvas` does not
exist in swb; a worker has no WebGL names. All three are backlog items.
(Amended: WebGL 1 is ADR 0180; `OffscreenCanvas` and WebGL in workers
are ADR 0183 sections 2 and 3.)

### 11. Tests

- **Unit tests, no driver** (in `just check`): the codec of `swb-gpu-ipc`
  with hostile input (lengths past the end, offsets past the area, unknown
  kinds, ids that do not exist, a file without seals or smaller than
  claimed: each ends the context or the channel, no panic); `GpuHost`
  against a test server in a thread that speaks the protocol over a socket
  pair (deadlines, kills, restarts, blame counts, with a fake process);
  the WebGL validation and shadow state of `swb-web` against a recorder
  without a GPU process (the error codes of each rule, from the
  specifications and the probe answers); `swb-gl-ffi`'s lint table,
  declaration and `SharedMemory` tests; all of `swb-glsl` (ADR 0061
  section 8).
- **GPU process tests** (`crates/swb/tests/gpu_process*.rs`, with
  `required-features = ["webgl"]`; they need EGL and llvmpipe): the real
  `swb --gpu-process` started by a `GpuHost` (the path from
  `env!("CARGO_BIN_EXE_swb")`, which Cargo builds with the test's
  features); contexts, draws, reads, present, resize, a crash, a hang (an
  endless shader, a normal command: the deadline kills the process, the
  contexts are lost, a restart works), the exit of the child when the
  parent dies, and the wrong-binary cases of section 1 (missing file, a
  file that is not `swb`, a default-feature build, a different build id).
  The test-only command (`TestCrash`: the process aborts) exists only
  with the Cargo feature `gpu-test-commands` of `swb-gpu` and
  `swb-gpu-ipc` (enabled by the test targets, never by `just run`, the
  release build or `--features webgl`), and the GPU process accepts it
  only when it was started with `--gpu-test-commands`, which only
  `GpuHost::for_tests` adds. A default or release build has neither the
  encoder nor the handler, so no page and no normal run can reach it.
- **Engine tests with the feature** (`crates/engine/tests/webgl*.rs`):
  the probe cases of `tools/probes/webgl-design.json` and new step 5 cases
  against Chromium's answers on llvmpipe; the voxel page's views against
  Chromium `--webgl llvmpipe` frames with the tolerance of step 1b
  (`docs/testing.md`), headless, in virtual time.
- **The test environment.** A helper in `swb-gpu-ipc`
  (`GpuHost::for_tests`, 30 s deadline; only the hang tests shorten it)
  starts the GPU process (the binary of section 1) with
  `__EGL_VENDOR_LIBRARY_FILENAMES` set to Mesa's vendor file (found in
  `/usr/share/glvnd/egl_vendor.d/` by the name of its library, as
  `tools/swbtools/webgl.py` does; `SWB_TEST_EGL_VENDOR_FILE` overrides)
  and `LP_NUM_THREADS=2`, and fails the test when the renderer is not the
  software renderer, so a test never runs on the GPU. The child is in the
  memory cap of the test binary (`.cargo/run-capped`).
- **Hostile cases** (`tools/swbtools/hostile_cases/webgl.py`, run with a
  `webgl` build): buffers and textures past the memory limits, 1,000
  contexts, a draw of 2^31-1 vertices, an endless shader, many programs,
  a context lost and restored in a loop, resizes in a loop.
- **Checks.** `just check` stays as it is: default features, no EGL, no
  `swb` with the feature. The tests that need EGL and llvmpipe are kept
  out of it by `required-features = ["webgl"]` on their test targets (the
  GPU process tests above, the engine tests `webgl*.rs`); a unit test file
  that needs only the feature uses `#![cfg(feature = "webgl")]`. A new
  `just check-webgl` builds `swb` with `--features webgl` in the test
  profile (the binary that the tests find, section 1), runs clippy with
  `--features swb/webgl`, runs those test targets and the tests of the
  crates that depend on `swb-gpu-ipc` with the feature, and the WebGL
  hostile cases. It needs EGL and llvmpipe: on a machine without them, its
  tests fail with a message that names the missing library (no silent
  skip). A commit that changes WebGL code passes `just check-webgl` as well
  as `just check`, as `check-media` for media code.

### 12. Amendment of M23 step 5a1: `swb-gl-ffi` and the protocol

Step 5a1 built `swb-gl-ffi` and the protocol of `swb-gpu-ipc`. These facts
change or add to sections 2, 3, 6 and 8:

- **Extension functions** (section 8, "Declarations"): `eglGetProcAddress`
  can give an address for a function that the driver does not support
  (EGL 1.5 §3.10), so the crate calls an extension function only when the
  extension string names it (`eglQueryDevicesEXT`: `EGL_EXT_device_enumeration`
  or `EGL_EXT_device_base`; `glGetGraphicsResetStatus`: OpenGL ES 3.2,
  `GL_KHR_robustness` or `GL_EXT_robustness`).
- **Display lifetime** (section 8): a candidate display that fails the
  test is not terminated either. The test context of a candidate is made
  current on the calling thread and released; the crate then forgets which
  context is current on that thread, so the next call of a context makes
  its own context current again (the review found calls that ran with no
  context after a second `Display::open`).
- **The safe layer** (section 8): objects are typed handles with the id of
  their context; the layer refuses a handle of another context, and a
  delete consumes the handle. The vertex shadow follows the driver because
  the layer checks the arguments of `vertexAttribPointer` by the error list
  of OpenGL ES 3.0.6 §2.9.6 and binds only live names. Queries are limited
  to fixed tables, because some write a list of driver-defined length.
  `GlContext`, `Display`, `Fence` and `SharedMemory` are neither `Send` nor
  `Sync`; doc tests that must fail to compile keep it so.
- **The declaration test** (section 8): `swbtools khronos-registry` writes
  the extract from `egl.xml` (EGL-Registry aa39a347) and `gl.xml`
  (OpenGL-Registry 6af574a1); 94 functions (11 EGL, 83 OpenGL ES). The
  test cannot tell `GLint` from `GLsizei` (the same type in Rust).
- **Messages** (section 2): the GPU process answers `Hello` with its own
  `Hello`; the kinds of the GPU process's messages start at 101, so a
  message in the wrong direction is an unknown kind.
- **`ProgramFailed`** (section 6): it carries two logs (the failing
  shader's and the program's), each cut at 30 KiB, so the message stays
  under 64 KiB.
- **`bufferData(size)`** (section 3): a record `BufferData::Zeroed(size)`;
  the GPU process fills the zeros (`glBufferData` with no data gives
  undefined contents). The GPU process must not allocate a zero buffer of
  the full size at once (the decoder allows up to 2 GiB).
- **Tests** (section 11): the tests that open EGL are behind the crate
  feature `driver-tests` (`required-features`), on llvmpipe through Mesa's
  vendor file; `just check-webgl` (step 5a2) runs them.

### 13. Amendment of M23 step 5a2: the GPU process and `GpuHost`

Step 5a2 built the GPU process (`swb-gpu`) and `GpuHost` with its
channels (`swb-gpu-ipc`, `host/`). These facts change or add to sections
1 to 5 and 11:

- **The control socket is the child's standard input** (sections 1 and
  2). The spawn puts the child's end at descriptor 0, the command line is
  `swb --gpu-process --ipc-fd 0`, and the GPU process takes the socket
  from `std::io::stdin()`; it refuses any other number. Reason: to take
  ownership of a raw descriptor number needs `unsafe` code, and the browser
  crates have none. No close-on-exec flag is cleared by hand.
- **What the child inherits** (section 1): the browser's environment (plus
  the variables of `HostConfig`) and its working directory; no descriptor
  other than 0, 1 and 2, because swb's sockets are close-on-exec. There is
  no `PR_SET_PDEATHSIG`: the child exits when its control socket reports
  end of file, which the kernel gives when the browser exits or dies.
- **Threads** (section 1): one I/O thread per socket (the control socket
  and each channel), all feeding one bounded queue of 256 messages in
  arrival order, and the GL thread. At most 64 channels and 64 contexts per
  GPU process; a further `Open` ends that channel only. A second `Open`
  of a channel id ends the new channel and leaves the first (each `Open`
  has a generation that its reader's messages carry). The browser's own
  limit of 32 live contexts per `GpuHost` (section 6) stays below the GPU
  process's cap.
- **Order of the replies of a flush** (section 3): `ProgramFailed` and
  `ContextLost` as they happen, then `Errors`, then `Consumed` after the GPU
  process has run all records of the flush (the command buffer and the
  flush's transfer data are free again), then `Completed` when the fences
  signal.
- **Records** (section 2, "The GPU process trusts nothing it reads"): a
  record that does not decode loses every context of its channel (the
  records after it cannot be found); a record that the safe layer refuses
  or that breaks a driver limit loses its context. A lost context keeps its
  ids until `DestroyContext`, so its later records still decode. The
  decoder caps a shader source at 16 MiB and a uniform list at 4 + 4096 x
  2056 bytes, because the GPU process copies them. Texture sizes, texture
  units, draw buffers and attachments are checked against the driver's own
  limits, not only against the protocol's. `BufferData::Zeroed` is filled
  in parts of 1 MiB.
- **A program that the driver rejected** (section 3, `ProgramFailed`): the
  GPU process does not use it (`useProgram(0)`) and drops the draws and
  uniforms while it is the current program. `shader_log` is `<stage>
  shader: <log>` of the first attached shader whose compile failed, or
  empty.
- **The drawing buffer** (section 4): a context whose size is over
  `min(MAX_RENDERBUFFER_SIZE, MAX_VIEWPORT_DIMS)` of the driver fails
  (`ContextCreated` with the reason); a resize over it loses the context.
  The present turns off the scissor test and rasterizer discard, blits
  (resolve, then a flipped blit into the present target), reads into the
  frame file and restores the page's state. The 5a protocol has no records
  for `clearColor`, `clearDepth`, `clearStencil`, `colorMask`,
  `stencilMask` and `scissor`, and these calls are not done in 5a (section
  10), so the GPU process restores their defaults; step 5b adds the
  records and restores the page's values.
- **Deadlines** (section 5): the deadline covers the start too (`Hello`
  and `Ready`). A reply that is already in the socket counts, even when the
  page reads it after its due time. Every send of the browser has a send
  timeout (the time left to the earliest outstanding reply, at most the
  deadline); a send that times out counts as a passed deadline. A request
  counts as outstanding from before its send. `present` and `request` first
  read the replies that are already in the socket. The GPU process never
  blocks on one page's socket: a reply that does not fit within 5 ms ends
  that channel only.
- **Blame** (section 5, replaces "the page whose channel had the late
  reply"): the GL thread runs the work of all channels in arrival order,
  so the oldest outstanding request blocks the others. On a passed
  deadline, the host blames the channel with the oldest outstanding
  request of the process, whichever channel noticed it. On a crash, it
  blames the channel with the oldest outstanding `Completed`, or, after a
  reset report, the channels with a guilty context. The host assigns blame
  once per process. A dropped channel first reads the replies in its
  socket and keeps its entry until the process ends, so the next page does
  not take the blame for a closed page's hang. Found by the review: the
  first version blamed the page that noticed first. Known gap: a page
  whose answered request still sits unread in its socket looks
  outstanding and can take the blame of a later page's hang (backlog).
- **Kill and reap** (section 5): after `SIGKILL` the host waits at most 2 s
  for the child to exit; a child that does not exit (stuck in the driver)
  is logged and reaped later. The browser never waits without a bound: once
  a message of the GPU process has begun, the whole message must come within
  1 s (one end time, not a timeout for each read: until 2026-12-24 a process
  that sent a byte now and then held the page's thread); a process that keeps
  sending other messages than the reply is late 1 s after the deadline; and
  the events without a request that a page has not taken (errors, program
  logs, query results) may have 16 MiB, then the process ends.
- **Test commands** (section 11): `TestCrash` is the message kind 99 on a
  channel; the process makes itself not dumpable and aborts (no core
  file). A normal `cargo build -p swb --features webgl` does not enable
  `gpu-test-commands` (the review checked the feature graph); only the test
  targets' dev-dependencies do.
- **Test helpers** (section 11): `GpuHost::for_tests(fallback, deadline)`
  and `GpuHost::start_for_tests(config)` (for a test that changes the
  child's environment). They set Mesa's vendor file, `LP_NUM_THREADS=2`
  and `LIBGL_ALWAYS_SOFTWARE=1`, and fail the test when the renderer is
  not the software renderer.
- **Declarations** (section 12): `glBufferSubData` added; 95 functions
  (11 EGL, 84 OpenGL ES).

### 14. Amendment of M23 step 5a3a: the context in the browser

Step 5a3a built `WebGL2RenderingContext` in `swb-web` (`webgl/`): the IDL
and its gating, ids, the shadow state, the sink, the limits, the state
calls and the buffers of the voxel page. These facts change or add to
sections 3, 4, 6, 9 and 10 (Chromium 148, measured on SwiftShader with
the probe cases `prototype`, `state-calls`, `buffer-calls`, `parameters`
and `not-done-calls`):

- **The IDL gating** (section 9): `[SwbFeature=name]` on an interface, a
  partial, a mixin or a member puts `#[cfg(feature = "name")]` on the
  generated module, its class registration, global names and dispatch, or
  on a member's trait method, native function and definition. The gated
  classes are numbered after all others, so the checked-in output is the
  same for both builds. A gated interface has no iterable and no
  `[Global]`. The dictionaries, enums and unions of `webgl.idl` and the
  class id constants are not gated: they compile in a default build as
  unused code, and no name reaches script.
- **Buffer types in overloads and unions** (ADR 0028): an `ArrayBuffer` or
  a `DataView` selects a buffer overload of its own type, a typed array
  selects one of any typed array type (Chromium, measured with
  `ImageData`; Web IDL §3.6 step 12.7 asks for the same element type), and
  a plain object no longer selects one; the
  union conversion tests the buffer types before callables and sequences,
  so a `Float32Array` is no longer converted as a sequence (Web IDL §3.2.25
  to §3.2.27, §3.6). This applies to every API, not only to WebGL.
- **The sink** (section 3): the context records into a `GpuSink`, with two
  implementations: the page's `Channel` and the tests' `Recorder`. One
  sink per script runtime (`ScriptRuntime::set_webgl_sink`); one flush per
  task, after the outermost microtask checkpoint. A sink error loses the
  context. Data up to 64 KiB goes inline, larger data through the
  transfer area.
- **Ids** (section 3): per context and kind, counted up from 1 and never
  reused; at 65,536 live buffers (or `u32::MAX` ids) a `create*` gives
  `OUT_OF_MEMORY` and an invalidated object.
- **Errors** (section 3): Chromium returns a code twice when its client
  and its GPU process both set it (`[1280, 1281, 1281]`); swb keeps one
  flag per code (`[1280, 1281, 0]`). `getBufferParameter` with no buffer
  bound gives 0 and `INVALID_OPERATION`, as Chromium.
- **Vertex attributes** (sections 7 and 10): `vertexAttribPointer` without
  an `ARRAY_BUFFER` and with offset 0 is valid in WebGL 2 and gives the
  attribute no buffer; the browser keeps that in its shadow and records
  nothing; a draw with that attribute enabled is `INVALID_OPERATION`. An
  offset over 2^31-1 is `INVALID_OPERATION` (Chromium).
- **Uploads over 64 MiB** (section 2): `bufferData` with more than 64 MiB
  of data gives `OUT_OF_MEMORY` with a warning until the protocol has a
  sub-data record. A zero-filled buffer can have up to 2^31-1 bytes.
- **Targets that 5a does not record** (section 10): `bindBuffer` to the
  copy, uniform, transform feedback and pixel targets follows the
  not-done rule for a buffer and changes nothing for `null`.
- **Limits** (section 6): `MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS` and the
  fragment form are the blocks' words plus the default block's components
  (ES 3.0.6 Table 6.32, as Chromium sums them). For
  `UNIFORM_BUFFER_OFFSET_ALIGNMENT` and `MIN_PROGRAM_TEXEL_OFFSET` a driver
  can only raise swb's value; ranges take the larger low and the smaller
  high end.
- **The drawing buffer** (section 4): `DRAW_BUFFERi` of the drawing buffer
  is `BACK` for every `i` below `MAX_DRAW_BUFFERS` (Chromium gives `BACK`
  for 0 and 1, where OpenGL ES says `NONE` for 1). The memory rule makes a
  5000 x 5000 canvas about 4940 x 4940; Chromium gives 5000 x 5000.
- **The prototype** (section 10): 227 functions (225 of the Khronos IDL,
  `makeXRCompatible` and `constructor`), 559 constants, six accessors,
  each function with Chromium's `length`; `WebGLObject` has no `label`.
- **Events** (section 5): `webglcontextlost` fires only at a canvas of the
  current document; a context of another document is lost without an
  event.

### 15. Amendment of M23 step 5a3b: shaders, programs, textures, framebuffers, draws

Step 5a3b added the rest of the voxel page's calls to the context. These
facts change or add to sections 2, 3, 6, 7 and 10 (Chromium 148, measured
on SwiftShader with this step's probe cases):

- **The checker in the calls** (section 3, ADR 0061): `compileShader` and
  `linkProgram` run `swb-glsl` in the browser; status, logs, locations and
  reflection come from it. The emitted texts go to the GPU process in
  `CompileShader` records at `linkProgram`, not at `compileShader`, and
  only when the link passes; a failed link records nothing.
- **Deleted shaders and programs** (section 3): a shader that
  `deleteShader` marked and that is still attached, and a program that
  `deleteProgram` marked and that is still in use, still answer the calls
  (`isShader`, `isProgram` give true; `compileShader` passes). After they
  are gone, a call gives `INVALID_VALUE` (`null` for queries).
  `getActiveUniform` of a program that did not link gives `INVALID_VALUE`,
  as Chromium (WebGL 2 §5 says `INVALID_OPERATION`). A program in use
  whose relink fails fails its draws (`INVALID_OPERATION`), as Chromium.
- **Draws** (section 7): the program in use is checked before the
  arguments; any enabled attribute without a buffer fails the draw, used
  or not; a draw of count 0 is checked as any other. The index range check
  reads the element array copy, with a cache per buffer.
  `MAX_ELEMENT_INDEX`: Chromium draws with an index of 2^31-1 while it
  reports 2^30-1; swb keeps the WebGL 2 rule (`INVALID_OPERATION`).
- **Texture uploads** (section 10): `texSubImage3D` with `null`, with a
  `srcOffset` past the view or at a level past the storage gives
  `INVALID_OPERATION`; a 2D canvas uploads straight (not premultiplied)
  pixels unless `UNPACK_PREMULTIPLY_ALPHA_WEBGL` is set; the region of an
  image source must lie in the image. Uploads of other formats than RGBA,
  RGB, RG and RED with `UNSIGNED_BYTE`, and from `HTMLImageElement` or a
  WebGL canvas, follow the not-done rule until step 5b.
- **Framebuffers** (section 3): attachments of different sizes give
  `FRAMEBUFFER_INCOMPLETE_DIMENSIONS`; depth and stencil of different
  images give `FRAMEBUFFER_UNSUPPORTED` (checked first); a color
  attachment past `MAX_COLOR_ATTACHMENTS` gives `INVALID_ENUM` in
  `framebufferTexture2D` (OpenGL ES 3.0.6 says `INVALID_OPERATION`) and
  `INVALID_OPERATION` in `readBuffer`. Not checked yet: fragment output
  types against the color buffer formats (the reflection has no output
  types) and shadow samplers against `TEXTURE_COMPARE_MODE`.
- **The protocol** (sections 2 and 12): records `DetachShader`,
  `TexParameterFloat` (levels of detail only), and the uniform values
  `Uint` and `Matrix` (without a transpose flag: the browser transposes).
  110 declared functions (11 EGL, 99 OpenGL ES). A link whose uniform
  list would exceed the record's caps (4,096 names, 8,192 elements) fails
  with the log "ERROR: too many uniforms"; Chromium links such a program
  when the driver's vector limits allow it.
- **Memory** (section 6): retained shader sources and link results count
  against 64 MiB per page; texture storage counts against the page's and
  the host's limits; the uniform value shadows count against the page's
  limit only.

### 16. Amendment of M23 step 5a4a: the present and context loss in the engine

Step 5a4a connected pages to the GPU process. These facts change or add
to sections 1, 4 and 5 (Chromium 148 on llvmpipe, probe cases
`present-reads`, `present-resize`, `present-screenshot`):

- **Host and channels** (section 1): the `swb` binary keeps one GPU host
  per process (the GUI, headless and automation pages); each new
  top-level document gets a new channel, so its blame count starts at 0;
  the script runtimes of a page share its channel. The engine polls the
  channel once per turn and gives the events to every runtime; each
  applies those of its own contexts.
- **When the present happens** (section 4, "Present", "Who waits"): step 1
  (flush and `Present`) runs at the end of every rendering update and at
  the start of a render; step 4 (the wait and the read into the bitmap)
  runs at the start of the render, before the display lists, because the
  display list takes the natural size of the canvas's image
  (`object-fit`). Reason for step 1 in the rendering update: a headless run
  renders only for screenshots, and Chromium clears the drawing buffer
  after two animation frames also headless.
- **The canvas bitmap** (section 4): it has the drawing buffer's size; the
  paint scales it to the box, `drawImage` to the canvas's size. For a
  clamped buffer with a non-default `object-fit` the image is placed
  differently from Chromium, which uses the canvas's `width` and `height`.
- **Reads** (section 4): `drawImage` of a WebGL canvas and `toDataURL` read
  the drawing buffer; `premultipliedAlpha: false` with (1, 0, 0, 0.5) reads
  `[255, 0, 0, 128]`. swb has no `toBlob`. A read over 4096 x 4096 gives
  transparent pixels (the read area is 64 MiB).
- **Resize** (section 4): setting `width` to its current value does not
  clear the drawing buffer; another size clears it and keeps the viewport.
- **The initial viewport** (sections 4 and 13): the GPU process sets the
  viewport and the scissor box to the drawing buffer's size when it makes
  the context (EGL 1.5 §3.7.3 starts a context without a surface at
  0 x 0; WebGL 1 §2.3 asks for the buffer's size). A resize does not
  change them.
- **Losses** (section 5): a context is lost by the GPU process (its end,
  its `ContextLost`), by `GpuSink::is_lost` (checked at each task end and
  poll) and by a failed record, transfer, flush or resize; these can be
  restored. The loss by the context limit cannot. The restore runs in the
  task after `webglcontextlost`. `Errors` and `ProgramFailed` apply at the
  context's next call. A lost context's canvas keeps its last frame (not
  measured in Chromium).

### 17. Amendment of M23 step 5a4b: `readPixels`, the voxel page, the hostile cases

Step 5a4b ran the voxel page against Chromium on llvmpipe and added the
WebGL hostile cases. These facts change or add to sections 4, 5, 6, 10
and 11:

- **`readPixels`** (section 10): done for a view, with and without
  `dstOffset`; the pixel pack buffer form gives `INVALID_OPERATION` (no
  pack buffers in M23). Chromium's order (probe case `read-pixels`):
  `null` and a `dstOffset` past the view give `INVALID_VALUE` before the
  enums; a bad format or type `INVALID_ENUM` before a negative size; then
  the framebuffer, the read buffer, the format and type pair, the view's
  type and size. Bytes of pixels outside the read buffer stay unchanged.
  The browser reads the part inside the read buffer in tight rows, in
  parts of at most 64 MiB, and applies the pack parameters itself.
  Departure: after `readBuffer(NONE)` on the drawing buffer Chromium
  still reads; swb gives `INVALID_OPERATION` (OpenGL ES 3.0.6 §4.3.2).
- **Resize** (section 4): a resize reaches the GPU process before the
  context's next record, present or read, so many resizes in one task
  make one. Before, 300 resizes of 4096 x 4096 in one task passed the
  5 s deadline.
- **Deadline** (section 5): the page's event loop wakes at the earliest
  due reply of its channel, so a passed deadline loses the contexts at
  once, not at the page's next task. In virtual time the loop does not
  wake at the GPU deadline while time jumps.
- **The driver's own memory** (section 6): the pages' limits do not count
  it; `drawArrays(POINTS, 0, 2^31-1)` makes llvmpipe allocate about
  2.4 GB a second. The GPU process sets `RLIMIT_DATA` after the display
  and its probe context exist: its data size at that time plus 3 GiB
  (2 GiB for the pages, 1 GiB for the driver), so the driver's own
  reservations at start do not count. Past it allocations fail, and the
  deadline or the driver's error ends the context; the GPU process's
  error names the limit. The limit counts virtual size (the heap and
  private writable mappings, not shared ones). Measured on the NVIDIA
  driver (620.70.06, RTX 3060, 2026-12-22): 20 MiB of data at the point
  where the limit is set (limit 3,092 MiB); the voxel page peaks at
  102 MiB; the NVIDIA driver keeps a copy of buffer data in the process
  (960 MiB of buffers: 1,009 MiB), but not of textures or drawing
  buffers (33 and 126 MiB). At the host's 2 GiB of buffers that makes
  about 2.1 GiB, 1 GiB under the limit (extrapolated: two top-level pages
  are needed to reach the host limit, and headless swb has one).
- **The voxel page** (section 11): all 11 probe cases equal Chromium 148
  on llvmpipe (the game state and WebGL call counts of 67 snapshots, the
  menus, save and load, the resolution drop, the boxes); the WebGL canvas
  of every view was measured bit for bit equal to Chromium's on the same
  driver (equal hashes). The test asserts the tolerance of step 1b, not
  the hash, because a Mesa update changes one side until the probe runs
  again.
- **Hostile cases** (section 11): the 8 cases of
  `tools/swbtools/hostile_cases/webgl.py` run in `just check-webgl` with
  the test build on llvmpipe; the runner counts the GPU process's resident
  memory. `SWB_GPU_DEADLINE_MS` (100 to 5,000 ms) can only shorten the
  deadline; the hostile cases use it for the endless shader and the long
  draw.

### 18. Amendment of M23 step 5b1: state calls, buffer ranges, vertex arrays

Step 5b1 added the state calls, `clearBuffer*`, the buffer ranges, the
vertex attribute values, `vertexAttribIPointer`, the divisors, the
instanced and range draws and the vertex array objects. These facts
change or add to sections 2, 3, 4, 7, 8 and 10 (Chromium 148, measured on
SwiftShader with the probe cases `state-calls-5b`, `stencil-consistency`,
`clear-buffer-calls`, `buffer-sub-calls`, `vertex-attrib-calls`,
`attrib-types`, `instanced-calls` and `vertex-array-calls`):

- **State values** (section 3): the clear color and the blend color are
  kept as given (not clamped); the clear depth, the depth range and the
  sample coverage value are clamped to [0, 1], NaN as 0; `STENCIL_REF`
  reads clamped to [0, 255]; `depthRange` with near above far gives
  `INVALID_OPERATION`; `lineWidth` of 0, less or NaN gives `INVALID_VALUE`,
  other values are kept (the driver clamps them). The draws check the
  stencil state of the two faces (WebGL 1 §6.11) only while the stencil
  test is on and the draw framebuffer has stencil bits. `clear` of an
  integer color buffer gives `INVALID_OPERATION`; `clearBuffer*` of a
  draw buffer that is `NONE` is no error.
- **The present** (section 4 step 3, section 13): the GPU process knows the
  page's clear values, color mask, depth mask and both stencil write
  masks from the records and restores them after its own clear.
- **Buffers** (sections 2 and 3): `COPY_READ_BUFFER` and
  `COPY_WRITE_BUFFER` are bound in the driver (they change no pointer's
  meaning; the pixel buffer targets stay unbound). An element array
  buffer binds to them too, and `copyBufferSubData` between an element
  array buffer and another gives `INVALID_OPERATION`, so the element array
  copies stay exact. `getBufferSubData` reads through the read area: the
  GPU process maps the buffer through `COPY_READ_BUFFER`
  (`glMapBufferRange`; OpenGL ES 3.0 has no `glGetBufferSubData`), copies
  and unmaps. Data over 64 MiB: `bufferData` records a zero-filled buffer
  and then `BufferSubData` parts of 64 MiB; the channel flushes and waits
  when the transfer area is full. Only a size over 2^31-1 still gives
  `OUT_OF_MEMORY`.
- **Vertex arrays** (sections 7 and 8): each vertex array (the default and
  the page's) has its own shadow in the browser and in `swb-gl-ffi`; the
  current attribute values and `ARRAY_BUFFER` belong to the context. The
  safe layer never binds vertex array object 0: its own vertex array
  object stands for the default one, and it is bound again when the page
  deletes the bound one. A deleted buffer leaves the context's bindings
  and the bound vertex array; a vertex array that is not bound keeps it
  (OpenGL ES 3.0.6 Appendix D.1.2, and Chromium): the browser keeps its
  state, element array copy and memory until no vertex array uses it, and
  the safe layer names buffers by a serial number, so a name that the
  driver gives again is another buffer. Before each draw the safe layer also
  asks the driver for the buffer binding of every attribute that it
  enabled and, for an indexed draw, of the element array, and refuses the
  draw when one is 0 (added after the review): the guarantee that no call
  reads client memory then does not depend on a driver that keeps a
  deleted buffer in a vertex array. The enabled flags come from the
  layer's own shadow, because only the layer enables attributes. Cost: one
  query per enabled attribute, one more for an indexed draw.
- **Attribute types** (section 10): a draw whose active inputs get values
  of another class (float, signed, unsigned) from their enabled arrays or
  current values gives `INVALID_OPERATION` (WebGL 2 §5); inputs that the
  program does not use are not checked. A draw of 0 instances checks no
  index range. `drawRangeElements` checks the indices against the buffer,
  not against [start, end], as Chromium.
- **The protocol** (section 12): 30 records and a buffer read request; 139
  declared functions (11 EGL, 128 OpenGL ES).

### 19. Amendment of M23 step 5b2: textures and samplers

Step 5b2 added `texImage2D/3D`, `texSubImage2D`, the other forms of
`texSubImage3D`, the copies, the compressed calls, samplers, every
`texParameter`, `getShaderPrecisionFormat` and the shadow sampler check.
These facts change or add to sections 2, 3, 6, 8 and 10 (Chromium 148 on
SwiftShader and llvmpipe, probe cases `tex-image-calls`,
`tex-image-3d-calls`, `copy-tex-calls`, `compressed-calls`,
`sampler-calls`, `sampler-draws`, `texture-pixels` and `image-sources`):

- **Images** (sections 3 and 6): the browser keeps each texture's images
  by cube face and level, with their internal format (sized, or unsized
  with its type: the effective format of OpenGL ES 3.0.6 Table 3.12) and
  size. The bytes of each image count against the page's and the host's
  limits, also the images that `generateMipmap` makes.
- **Zeros** (sections 2 and 3): `texImage*` with `null` and
  `copyTexImage2D` record an image without data. The GPU process fills it
  with zeros in uploads of at most 1 MiB, and so every level and face of
  `texStorage*` (WebGL 2 §3.7.6; before step 5b2 the contents of the
  storage were the driver's). `copyTexImage2D` records the copy of only
  the part of its rectangle that is in the read framebuffer, so the rest
  stays zero; `copyTexSubImage*` copies the same part and leaves the rest
  unchanged (WebGL 1 "Reading Pixels Outside the Framebuffer").
- **Uploads over 64 MiB** (section 2): an image without data, then sub
  uploads of whole rows, at most 64 MiB each, with the page's unpack
  parameters (the row and image skips move into the start of the data).
- **The transfer sizes** (section 8): `swb-gl-ffi` computes the bytes of
  every upload by OpenGL ES 3.0.6 §3.7.2 and refuses shorter data; a 2D
  upload has no image height and no image skips. A driver test uploads
  every format and type of Tables 3.2 and 3.3 with an unusual layout,
  from memory that ends at an unreadable page: llvmpipe reads no byte
  past the computed size.
- **Draws** (section 10): texture completeness does not change the errors
  of a draw (Chromium checks an incomplete texture like a complete one;
  the driver samples it as (0, 0, 0, 1)). A shadow sampler needs a depth
  texture with `TEXTURE_COMPARE_MODE` `COMPARE_REF_TO_TEXTURE`, another
  sampler a texture without it. The comparison mode and the minifying
  filter of a bound sampler object replace the texture's.
- **Image sources** (section 10): `HTMLImageElement` (the engine's
  decoded image), 2D and WebGL canvases and `ImageData` work. An image
  that is not complete or is broken gives `INVALID_VALUE`, and so does an
  internal format outside the image source table. `HTMLVideoElement`
  stays not done. Conversions from images into `5_6_5` and `5_5_5_1` keep
  the high bits; `4_4_4_4` and `2_10_10_10_REV` round. An upload copies
  only the bytes of a view, and the rows and columns of an image source,
  that the driver reads (added after the review); a region over 256 MiB
  gives `OUT_OF_MEMORY`. A charge for a new image counts only the
  difference to the image it replaces, and `generateMipmap` charges the
  whole chain or nothing.
- **Errors that Chromium measures and the specifications do not say**:
  `texSubImage2D` with `null` gives `INVALID_VALUE`, `texSubImage3D` with
  `null` `INVALID_OPERATION`; `copyTexSubImage3D` into a level that does
  not exist gives no error and copies nothing (OpenGL ES 3.0.6 says
  `INVALID_OPERATION`; swb follows Chromium).
- **Compressed textures** (section 10): `INVALID_ENUM` after the target
  and texture checks; the pixel buffer forms give `INVALID_OPERATION`
  (Chromium's order).
- **The protocol** (section 12): 8 records (ops 73 to 80) and
  `IdKind::Sampler`; 149 declared functions (11 EGL, 138 OpenGL ES).

### 20. Amendment of M23 step 5b3: renderbuffers, blits, queries, syncs

Step 5b3 added renderbuffers, `framebufferTextureLayer`,
`blitFramebuffer`, `invalidate(Sub)Framebuffer`,
`getInternalformatParameter`, queries, sync objects, the fragment output
rule of the draws, `getUniformIndices` and `getActiveUniforms`. Step 5b
is done: every member of the list in section 10 works, and only the
members of "Not in M23" follow the not-done rule. These facts change or
add to sections 2, 3, 4, 6 and 10 (Chromium 148 on SwiftShader and
llvmpipe, probe cases `renderbuffer-calls`,
`framebuffer-renderbuffer-calls`, `framebuffer-texture-params`,
`framebuffer-layer-calls`, `blit-calls`, `invalidate-calls`,
`internalformat-calls`, `query-calls`, `sync-calls`, `output-types`,
`uniform-indices`, `blit-pixels` and `query-sync-results`):

- **Renderbuffers** (sections 3 and 6): the binding is the browser's
  only. The storage record names the renderbuffer; the GPU process binds
  it for the call, clears the new image (WebGL 1 §4.1) through a
  framebuffer of its own and restores the page's state. The browser
  rounds the samples up to the format's smallest count that is not
  smaller; the bytes times the samples count against the page's and the
  host's limits. A deleted renderbuffer or texture stays charged while a
  framebuffer that is not bound keeps it, because the driver keeps it
  too; the bytes go back when the last such framebuffer lets it go
  (added after the review; before, a delete gave them back at once, and
  a page could pass its limit). `DEPTH_STENCIL` is `DEPTH24_STENCIL8` and
  reads back as `DEPTH_STENCIL`; `framebufferRenderbuffer` takes only a
  renderbuffer that was bound once.
- **Sample counts** (section 6): `Ready` carries the driver's sample
  counts of every renderbuffer format (`glGetInternalformativ`). The
  browser keeps those up to `MAX_SAMPLES` and none for integer formats (an
  OpenGL ES 3.2 driver such as llvmpipe gives some; OpenGL ES 3.0 and
  Chromium give none).
- **Completeness** (section 3): sample counts that differ give
  `FRAMEBUFFER_INCOMPLETE_MULTISAMPLE`; one image at two color
  attachments gives `FRAMEBUFFER_UNSUPPORTED`; a layer past the depth of
  its level has no image.
- **Blits** (section 4): the page's framebuffer 0 is the drawing buffer's
  framebuffer, multisampled with `antialias`, so a blit into it gives
  `INVALID_OPERATION` and a blit from it must keep its rectangle, as in
  Chromium. Chromium adds three errors to OpenGL ES 3.0.6 §4.3.3: a buffer
  of the mask that the read framebuffer does not have and the draw
  framebuffer has, the same image as source and destination, and a
  rectangle whose span does not fit an `int`. The driver clips a source
  rectangle to the read framebuffer (the destination pixels outside stay,
  as in Chromium on llvmpipe); the browser does not clip.
- **Queries** (section 3): `endQuery` records a serial of the context.
  After the fences of a flush signaled, the GPU process reads the result
  of the last end of each query in that flush (`QUERY_RESULT_AVAILABLE`
  first, never a read that waits) and sends `QueryResults` before the
  flush's `Completed`; a result that is not there yet keeps the flush
  pending, under the deadline, and the results already read are kept.
  The browser applies a result between tasks, for the end of its serial.
  Deleting an active query ends it first. A new GPU process starts its
  flush numbers again; the page starts its count of completed flushes
  again with it.
- **Sync objects** (section 3): no driver object and no record. A sync
  belongs to the task that made it: at each task end the page notes the
  newest flush that has not completed, and a sync is signaled when the
  flushes of its task and of the tasks before it completed.
  `clientWaitSync` gives `CONDITION_SATISFIED` the first time it sees the
  sync signaled and `ALREADY_SIGNALED` after; a timeout over 0 gives
  `INVALID_OPERATION`. Chromium signals the sync of a timer task later
  than swb (still unsignaled two animation frames after it; WebGL 2
  §5.14.13 allows both). In virtual time a task that made a sync or ended
  a query waits at its end for the `Completed` of its flush.
- **Fragment outputs** (section 10): the checker's reflection keeps the
  types of the outputs. Each draw buffer with an image needs an active
  output of its class at its location (also when the shader has no
  outputs), except while rasterizer discard is on or the color mask is all
  false (Chromium, measured).
- **Invalidation** (section 10): the arguments are checked; nothing is
  recorded.
- **The protocol** (sections 2 and 12): 10 records (ops 81 to 90),
  `IdKind::Renderbuffer` and `IdKind::Query`, the message `QueryResults`
  (kind 111) and the sample counts in `Ready`; 156 declared functions
  (11 EGL, 145 OpenGL ES).

## Consequences

- swb gets a second process, started from the same binary. The GPU
  process can crash or hang without the browser; the price is the
  protocol, the shadow state in the browser and about 0.01 to 0.06 ms per
  frame. A `webgl` build of `swb` carries the `unsafe` code of
  `swb-gl-ffi` in the browser process too, but only the GPU process runs
  it. The tests need a `swb` binary with the feature that is not stale
  (section 1).
- In the GUI a shader that does not end freezes the window for at most
  the 5 s deadline (section 4).
- The WebGL rules are implemented once, in the browser, and checked again
  for memory safety in the GPU process; the driver sees only validated
  commands and the checker's shaders.
- Most WebGL calls never wait for the GPU process; only the calls of
  section 3's table do. A page that reads pixels every frame pays a round
  trip per read, as in Chromium's GPU process.
- swb reports the same limits on every test driver; a page can see lower
  limits than in Chromium (texture units, draw buffers, line width).
- A machine without EGL or without robust buffer access has no WebGL; the
  rest of swb is unchanged there.
- Backlog items: an asynchronous present in the GUI; sandboxing of the
  GPU process; transform feedback,
  uniform buffers, pixel buffers, the other texture sources; extensions
  (at least a compressed texture suite and `WEBGL_lose_context`); WebGL 1
  and GLSL ES 1.00; `OffscreenCanvas` and WebGL in workers; macOS and
  Windows graphics back ends.
