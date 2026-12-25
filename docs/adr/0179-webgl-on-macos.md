# ADR 0179: WebGL 2 on macOS

- Status: accepted (2026-12-24)
- Applies to: `crates/gl-ffi`, `crates/gpu`, `crates/gpu-ipc`,
  `crates/glsl`, the feature `webgl` of `swb`, `swb-web`, `swb-engine` and
  `swb-automation`, `tools/macos/`
- Amends: ADR 0060 (sections 6, 7, 8 and 11) and ADR 0061 (section 5) for
  macOS. Linux is unchanged.

## Context

ADR 0060 gives swb's WebGL 2: a GPU process that runs the pages' command
records on OpenGL ES 3.0 contexts (EGL, Mesa or another driver of Linux),
with robust buffer access, sealed memfds for the shared memory, and a
memory limit. ADR 0061 gives the shader checker, whose output is GLSL ES
3.00.

macOS has none of these parts. It has no EGL and no OpenGL ES. It has no
memfd and no file seals. It has no memory limit that a process can set
for itself. Its OpenGL has no robust buffer access.

The port keeps what a page sees: WebGL 2 contexts, GLSL ES 3.00, the
limits and the errors of the original. It adds no WebGL 1, no extension
and no member that the original does not have.

All behaviour of macOS that this ADR names is measured (macOS 26.4, an
Apple M1 Max, Chrome 159 for the comparisons; the section "Measurements"
has the numbers). No source of another browser, of ANGLE, of Mesa or of a
game engine was read (ADR 0021).

## Decision

### 1. The backend: the system's OpenGL 4.1 core profile through CGL

The GPU process uses the OpenGL framework of macOS
(`/System/Library/Frameworks/OpenGL.framework`): a pixel format and
contexts of the OpenGL 4.1 core profile from CGL, without a window and
without a drawable. All drawing goes to framebuffer objects, as on Linux
(ADR 0060 section 4).

OpenGL 4.1 has `ARB_ES2_compatibility` in its core and nearly every
function of OpenGL ES 3.0 with the same signature. The layer makes up
the rest (section 5).

Rejected:

- **ANGLE** (OpenGL ES on Metal). It is what Chromium uses, and it has
  robust buffer access. It is a large C++ dependency that swb would have
  to build and ship, and a second graphics stack next to the one of
  Linux: too much for a port.
- **A Metal backend of our own.** It needs a translation of every
  command and of the shaders to the Metal Shading Language: a new
  renderer, not a port.

Apple has deprecated OpenGL. It still ships it, and the accelerated
renderer runs on Metal. If Apple removes it, the first choice becomes
necessary; the seam for it is the crate `swb-gl-ffi`.

**Update (2026-12-24).** Metal was considered again.
The backend stays OpenGL: the accelerated renderer is a layer on
Metal already ("4.1 Metal"), it holds 60 frames a second with 20 % of a
core, and what pages miss (uniform blocks, GLSL ES 1.00, WebGL 1,
extensions, texture sources, pixel buffers, transform feedback) is missing
above the driver, in shared code, for every backend. Metal would add a
shader translator and a second implementation of all state for the same
pages. The cost that was left was in the browser: see "Speed" below.

### 2. Loading: at run time, with our own declarations

As on Linux (ADR 0060 section 8), nothing links against the driver. The
GPU process opens the framework with `libloading` and reads each function
by `dlsym` (the framework has no `eglGetProcAddress`: every function of
the core profile is an exported symbol). The browser process never loads
it.

The declarations are our own: the table of OpenGL ES functions of the
shared loader, six CGL functions, six more OpenGL functions, and
`proc_pid_rusage` of the system library. The declaration test compares
the OpenGL ES table with the Khronos extract (without the EGL and the
reset-status entries) and the macOS tables with their own extract
(`crates/gl-ffi/tests/data/macos-commands.txt`, written by hand from the
public SDK headers `OpenGL/gl3.h`, `OpenGL/OpenGL.h`, `CGLTypes.h` and
`libproc.h`: types and parameter order only).

`glInvalidateFramebuffer` is not in OpenGL 4.1. It is a hint, so the
table holds a function that does nothing.

All `unsafe` code of the port is in `swb-gl-ffi`, under the rules of ADR
0060 section 8. One `unsafe impl Send` is new: `SharedMapping`, the
browser's mapping of a shared file (section 4).

### 3. Renderers: accelerated in the browser, software in the tests

`Display::open` asks CGL for the accelerated renderer and, if there is
none, for Apple's software renderer (`kCGLRendererGenericFloatID`). The
environment variable `SWB_WEBGL_RENDERER` (`software` or `accelerated`)
names one of them and excludes the other.

The tests run on the software renderer only, as the tests of Linux run
on llvmpipe only (ADR 0060 section 11): `GpuHost::for_tests` sets
`SWB_WEBGL_RENDERER=software` for its GPU process and fails unless the
renderer string names "Apple Software Renderer". The driver tests of
`swb-gl-ffi` do the same. They pass on the accelerated renderer too
(`SWB_WEBGL_RENDERER=accelerated SWB_DRIVER_TESTS_ON_GPU=1`, run by
hand).

### 4. Shared memory without seals

A shared file is a POSIX shared memory object: `shm_open` with
`O_CREAT | O_EXCL` and a name that is unlinked at once, then one
`ftruncate`.

What protects against `SIGBUS`: the kernel of macOS lets the size of a
shared memory object be set exactly once. Every later `ftruncate` fails
(`EINVAL`), from any process. So an object that has its size can never
shrink, and a mapping of it never faults. This stands for the seals
`F_SEAL_SHRINK` and `F_SEAL_GROW`.

The receiver checks what it maps (`check_received_file`, and again in
`SharedMemory::map`): `fstat` gives no file type (a regular file, which
its owner can truncate, has one), and the size is set and covers the
announced length (the kernel rounds the size up to the page). A file
that fails the check is refused as a file without seals is on Linux.

A shared memory object cannot be read or written by offset (`pread` and
`pwrite` fail). So the browser maps its files too, through the safe type
`SharedMapping` of `swb-gl-ffi`. `swb-gpu-ipc` stays free of `unsafe`
code; on macOS it depends on `swb-gl-ffi` for this type and for the
creation of the objects. No Rust reference to shared bytes exists on
either side: bytes are copied in and out, as before.

### 5. OpenGL ES 3.0 on OpenGL 4.1: what the layer makes up

- **No robust buffer access.** An out-of-range draw crashes Apple's
  software renderer. The layer checks every draw before the driver sees
  it (`mac/bounds.rs`, `mac/draws.rs`): for each enabled attribute array
  that the current program reads, the last byte that the draw reads must
  be inside the buffer; for an indexed draw, the indices must be inside
  the element array buffer, and the largest index (without the restart
  index) is the last vertex. The layer takes the attribute layouts from
  the driver at the draw, the buffer sizes from its own record of each
  buffer, and the indices from a copy of the element array that it reads
  back after a write. A draw that fails the check is not done:
  `Error::OutOfRange`, which the GPU process turns into
  `INVALID_OPERATION` for the context (WebGL 1.0 section 6.6); the
  context lives on. An enabled array that the program does not read, and
  any array that is too short when the draw has no vertex (no indices,
  or restart indices only), is switched off for the draw, so the driver
  cannot read it either. This is what Chromium does on macOS, measured:
  `INVALID_OPERATION` and no drawing for a read outside a buffer, no
  error for an array that the program does not use.

  The check must cost the same for every page. The largest index of a
  range comes from the largest index of each block of 4,096 indices
  (made once after a write, for each index type that a draw uses) and a
  scan of the partial blocks at the two ends of the range. A deleted
  buffer stays readable through the vertex array objects that are not
  bound (OpenGL ES 3.0.6 Appendix D.1.2), so the layer keeps its size
  and its index copy while a reference count of the vertex array
  objects' references to the buffer is above 0; a deletion of a buffer
  or of a vertex array object costs a fixed number of steps.
- **Reads** go through the checked ranges of the shared layer
  (`SharedRange`, `BytesMut`), which do not depend on the driver.
- **Primitive restart.** OpenGL ES has a fixed restart index; OpenGL 4.1
  has `glPrimitiveRestartIndex`. The layer enables restart and sets the
  index of the index type before each indexed draw.
- **Formats.** `LUMINANCE`, `ALPHA` and `LUMINANCE_ALPHA` textures are
  `R8` and `RG8` textures with a swizzle. Each `glTexImage2D` and
  `glTexImage3D` sets the swizzle of its format, and a `glTexStorage2D`
  or `glTexStorage3D` that gave the texture its storage sets the plain
  one. Unsized `RGB` and `RGBA` get the sized formats that OpenGL ES 3.0
  names for them. A copy from a framebuffer into an `ALPHA` or a
  `LUMINANCE_ALPHA` texture (`copyTexImage2D`, `copyTexSubImage2D`,
  `copyTexSubImage3D`) must store the alpha of the framebuffer, and the
  driver's copy into `R8` or `RG8` stores red, or red and green. The
  layer does these copies itself: it reads the rows as RGBA bytes, at
  most 4 MiB at a time, and uploads the channels that the format keeps
  (`mac/formats.rs`). It knows the format from the swizzle of the
  texture.
- **Limits.** `MAX_ELEMENT_INDEX`, `MAX_VARYING_COMPONENTS`,
  `ALIASED_POINT_SIZE_RANGE` and `MAX_SERVER_WAIT_TIMEOUT` come from
  other queries or are constants.
- **State of OpenGL ES that is always on:** `PROGRAM_POINT_SIZE`,
  `TEXTURE_CUBE_MAP_SEAMLESS`, `FRAMEBUFFER_SRGB`, and a vertex array
  object as the default one.
- **Calls that the core profile refuses:** a line width over 1 is 1;
  the hint `GENERATE_MIPMAP_HINT` is not passed on.
- **Robustness queries.** `reset_status` reads the restart status of CGL
  (section 11). The context information reports robust access, because the
  layer's check gives what the browser needs from it.

### 6. Shaders: the dialect GLSL 4.10 of `swb-glsl`

Apple's compiler takes no GLSL ES 3.00. The checker gets a dialect
(`swb_glsl::Dialect`, a field of `Limits`): `Es300` (the default, and
the text of Linux, unchanged) and `AppleGl410`. `Dialect::native()` is
the one of the system. `crates/glsl/src/emit/apple.rs` holds the
differences, with the exception that the list names:

- the version line `#version 410 core` (GLSL 4.10 takes the precision
  statements and qualifiers and gives them no meaning);
- helper functions for `packSnorm2x16`, `unpackSnorm2x16`,
  `packHalf2x16` and `unpackHalf2x16`, which GLSL 4.10 does not have;
- the values of four built-in constants that Apple's compiler does not
  know;
- `invariant` on a fragment input whose vertex output is `invariant`
  (GLSL 4.10 wants them equal; GLSL ES has none on inputs);
- no empty statement and no empty block directly in a `switch`: both
  make Apple's compiler end the process;
- a flag in place of a `continue` in a `switch` in a loop: Apple's
  linker refuses such a program;
- an expression with an effect that Apple's compiler evaluates wrongly
  (`&&`, `||`, `?:` without a result, `.length()`, an index of an
  `inout` argument) is written as statements (`effects.rs`, `lower.rs`;
  ADR 0185);
- the value of each call of a built-in function that the checker folded
  (GLSL ES 3.00 section 4.3.3), in place of the call: a literal, or a
  constructor of literals. Apple's compiler takes fewer calls as
  constant expressions than GLSL ES 3.00 has: no call of a helper
  function, no `inverse`, no `determinant` (in an array size). And a
  global constant from `inverse` of a `mat3` or a `mat4` ends the
  process on the accelerated renderer. The checks give the values to
  the emitter only for this dialect (`Info::folded_calls`).

With this dialect, the driver compiles and links each case of the driver
test (`crates/swb/tests/gpu_process_shaders.rs`): the 465 programs and
553 single shaders of the recorded data that the checker accepts within
the driver's limits, and 86 shaders with constant expressions that were
written for this dialect, 1,104 cases in all.

The dialect is a value, not a `cfg`: its tests run on every system.

`swb-gl-ffi` gives text in GLSL ES 3.00 the version line of GLSL 4.10
(`mac/shaders.rs`), so that a shader that needs nothing else of the
dialect compiles. The tests' hand-written shaders rely on this.

### 7. The sockets

- macOS has neither `MSG_NOSIGNAL` nor `MSG_CMSG_CLOEXEC`. Rust ignores
  `SIGPIPE`; the receiver sets close-on-exec on each received descriptor.
- **A socket in transit must stay open in its sender.** On macOS a
  socket that travels in an `SCM_RIGHTS` message and that its sender has
  closed is damaged in about half of the cases: the receiver reads the
  end of the stream at once. Descriptors of shared memory objects do not
  have this fault. So the browser keeps its copy of the GPU process's
  end of a channel socket until the first reply arrives on the channel.
  While it holds the copy, the end of the GPU process does not close the
  channel; a wait in that time also asks the host whether the process
  still holds its control socket (`mac/channel.rs`). A GPU process that
  ends one channel and goes on does it with a shutdown of the socket
  (every such place of `swb-gpu` does), which the browser reads as the
  end of the stream also while it holds the copy.
- **A control message that the kernel cuts** opens every descriptor in
  the receiver but gives only the numbers of those that fit, and it
  leaves the full length in the header. `rustix` 1.1.5 trusted that length
  (a panic in a debug build); 1.1.7, in use now, does not, but the
  descriptors without a number stay open. One `sendmsg` passes at most 254 descriptors, so the
  receive buffer has room for 254: nothing is cut, and the receiver
  closes the descriptors that are too many. A cut message is never read.
- macOS cannot make a socket pair with close-on-exec in one step. A lock
  covers the making of socket pairs and the start of the GPU process, so
  that no other GPU process inherits a socket.

### 8. Memory

`setrlimit` refuses the memory limits on macOS or does not enforce them.
The accelerated renderer can grow without bound in one draw (about
0.8 GB a second for `drawArrays(POINTS, 0, 2^31-1)`). A thread of the
GPU process reads the process's physical footprint (`proc_pid_rusage`)
every 50 ms and ends the process when the footprint is more than the
footprint at the start plus 5 GiB. The browser treats this end as any
crash of the GPU process (ADR 0060 section 5). 5 GiB: the 2 GiB that the
browser counts for the pages' objects, twice (the software renderer
keeps two copies of a texture), and 1 GiB for the driver and the process
as on Linux. The bounds check keeps a copy of each index buffer that a
draw used; the copies count in the footprint (not measured).

The process ends itself with `SIGKILL`, also for the test command
`TestCrash`: an abort would write a crash report for each end.

### 9. The browser's side

The browser's code is the code of Linux. Four places know macOS (the fourth
is the version text of `crates/swb/src/about.rs`):

- `checker_limits` (`crates/web/src/webgl/programs.rs`) gives the
  checker the dialect of the system (`Dialect::native()`).
- The channel maps shared memory in place of reads and writes by offset
  (section 4), inside `swb-gpu-ipc`.
- `tools/macos/bundle.sh` builds the application with the feature
  `webgl`. The GPU process is the application's own binary, started with
  `--gpu-process`. It opens no window, makes no connection to the window
  server and is not an application for the system: it has no icon in the
  Dock (measured: `lsappinfo list` names one `swb`, the browser).

The page gets `INVALID_OPERATION` from `getError` after a draw that the
layer refused. The browser has no vertex range check of its own, as on
Linux, where the driver's robust access stands for it.

### 10. Tests

The tests of Linux run on macOS, on Apple's software renderer:
`tools/macos/check.sh` (`just check-macos`) builds with the WebGL
features and runs the crates that it is given; `check.sh webgl` is the
crates of `just check-webgl`. docs/testing.md ("WebGL on macOS") has the
commands, the numbers and what cannot run.

Where Apple's software renderer gives another value than llvmpipe, the
test keeps the value of Linux and has a value for macOS with the reason:

- `MAC_DEPARTURES` in `crates/engine/tests/webgl.rs`: 11 values of two
  cases (the bits of 16-bit renderbuffer formats, `RGBA8UI` above 255,
  the samples of pixels on an edge, two sRGB values).
- `limits()` in `crates/swb/tests/gpu_process_shaders.rs`: 16 texture
  units per stage, so the two recorded cases with 32 samplers are not
  compiled by the driver.
- The voxel game test (`crates/automation/tests/voxel_game.rs`) compares
  with Chromium on llvmpipe; no value changed. Apple's software renderer
  draws about one frame of the game a second, so on macOS the pages get
  one hour for their long tasks and an `eval` step of
  `swb_automation::run_steps_within` waits for its promise as long as
  the caller's patience. The test takes about 10 minutes.

On macOS the first start of a binary that was just built can take more
than a second. `GpuHost::start_for_tests` runs the binary once
(`--version`) before the first GPU process of a test program, so that a
test with a deadline of 1.5 s does not see this start.

### 11. Work that hangs the GPU

Added on 2026-12-25. Before, a page could hang the GPU again and again.

**What macOS does** (measured on an M1 Max, macOS 26, with a program in C and
with the GPU process):

- The system ends an endless shader on the accelerated renderer by itself,
  after 0.34 to 0.6 s (once 2.9 s), and drops the work that waits behind it,
  of other contexts and of other programs too. The fences of the dropped work
  signal, `glGetError` gives no error, and every context works on.
- For some time after such a hang the system is stricter: it ends the next one
  after 0.09 to 0.2 s, and also finite draws that are too long for it.
- At the third hang of a process within a few seconds, the system ignores the
  work of the process and OpenGL ends the process. The browser then blames
  the page with the oldest flush, which can be another page than the one that
  hung the GPU.
- `CGLGetParameter(kCGLCPGPURestartStatus)` gives 1 once for each context
  whose work was dropped, for the guilty ones and the others alike. Apple's
  header says "current context caused recent GPU restart"; that is not so for
  the others. A call takes 0.06 µs, at most 5 µs while the GPU works.
- Eight ordinary 3D pages (three.js, Cesium, Babylon.js, OpenStreetMap) got no
  such mark in 9 s each.

**The rule.** `GlContext::reset_status` gives `GL_UNKNOWN_CONTEXT_RESET` for
the mark, and `Restarts` (`crates/gpu/src/mac.rs`) judges it after each
completed flush. The work is guilty if it ran for 250 ms or longer, or if it
is the second restart within 10 s in this GPU process; else its frame is lost
and nothing more happens, as before. The server looks at the flushes in the
order of their arrival, so the first mark of a restart belongs to the oldest
work; marks within 50 ms after it belong to the same restart and do not count.

A guilty context takes the way of Linux (ADR 0060 section 5): the process
reports it and ends, all contexts are lost and can be restored, and the page is
blamed. After three blames the page has no WebGL until it navigates; after five
ends of the GPU process WebGL is off for the session. A page that hangs the
GPU in every frame lost WebGL after about 1.3 s.

**Limits.** The system does not say who caused a restart, so the rule can be
wrong in both directions:

- A page of swb is blamed once if another program hangs the GPU for 250 ms or
  longer while the page draws, or twice within 10 s for a shorter time.
- The time counts from the end of the flush's records (or from the end of the
  flush before it) until the GL thread sees the fence, so it includes waiting
  behind other work. A GL thread that is busy for more than 50 ms between two
  looks can count one restart twice.
- Work that a present or a read submits has no flush of its own; its mark is
  judged with the next flush of the context.
- A page that drops its context right after the endless draw is not judged,
  because the mark goes with the context. The system's own limit (the third
  hang) and the five ends of the GPU process in a session hold there.

The times are from one machine.

**Tests.** Unit tests of `Restarts`; a driver test of the query; and
`a_page_that_hangs_the_gpu_again_and_again_loses_webgl`
(`crates/swb/tests/gpu_process.rs`), which hangs the GPU of the machine and so
runs by hand only. In it a second page draws at the same time and is never
blamed.

## Known differences

- A draw without a program in use gives `INVALID_OPERATION` in the core
  profile (OpenGL ES draws nothing without an error). The browser never
  sends such a draw.
- A blit from an sRGB buffer to a linear one copies the stored values
  (OpenGL ES converts).
- Textures with 32-bit float or depth formats are complete with `LINEAR`
  filters (in OpenGL ES 3.0 they are not).
- Apple's software renderer keeps more bits than a 16-bit renderbuffer
  format has (`RGB565`, `RGB5_A1`, `RGBA4`, also `RGB10_A2`), does not
  clamp a value over 255 in `RGBA8UI`, and has its own sample positions.
  The accelerated renderer gives the values of Chrome on this Mac. The
  engine's test lists the values as departures for macOS.
- A scaling blit whose rectangle has a side near 2^31 does not end on
  Apple's software renderer; the deadline ends the GPU process (ADR 0060
  section 5). The accelerated renderer does the blit as Chrome does.
- A program of deeply nested function calls can take the accelerated
  renderer more than the deadline of 5 s to compile (20 functions that
  each call the one before twice: more than 5 s; the software renderer:
  1.1 s). The host ends the GPU process and blames the page, as for any
  command that does not end; three blames end WebGL for the page.
- An endless shader on the accelerated renderer: the system ends the
  GPU's work ("Caused GPU Hang Error" in the log of the GPU process) before
  the deadline, and the page loses its context by the rule of section 11. On
  the software renderer, as on llvmpipe, the deadline ends the GPU process.
- A send into a channel whose other end did a shutdown does not fail
  while the browser holds its copy of that end (section 7). The next
  wait reads the end of the stream.
- The value of a constant call with an undefined result (`sqrt(-1.0)`)
  is the checker's, not the driver's.
- The accelerated renderer reports a framebuffer without a depth
  attachment, without an enabled draw buffer and with a read buffer on a
  missing attachment as unsupported.
- The read-back of an element array after a write can stall the
  accelerated renderer (about 1.8 ms for a buffer that is rewritten
  every frame).
- A draw of points by a program that does not write `gl_PointSize` makes
  the accelerated renderer fall back to software for that draw (the
  point size is undefined in OpenGL ES too).
- The limits are the driver's: 16 texture units per stage, for example
  (Mesa: 32).

## Measurements

macOS 26.4, Apple M1 Max. Renderers: "Apple Software Renderer" (4.1
APPLE-23.1.1) and "Apple M1 Max" (4.1 Metal - 90.5). The scratch programs
of the measurements are not in the repository.

**Shared memory.** `shm_open` gives a descriptor with close-on-exec.
`ftruncate` works once; every later one fails with `EINVAL`, also from a
child process. `fstat` gives a size rounded up to the page (16,384) and
no file type bits. `pread`, `pwrite` and `lseek` fail (`ESPIPE`), `write`
fails (`ENXIO`); a mapping longer than the object fails. A name has at
most 31 characters.

**Memory limit.** `setrlimit` of `RLIMIT_DATA`, `RLIMIT_AS` and
`RLIMIT_RSS` fails with `EINVAL` or has no effect.
`drawArrays(POINTS, 0, 2^31-1)` with a program without attributes: the
software renderer stays at 5 MiB, the accelerated renderer grows by
about 840 MiB a second. 1 GiB of objects (16 of 4096 x 4096 RGBA8), as
physical footprint: software renderer 2,119 MiB for textures, 1,094 for
buffers and for renderbuffers; accelerated 1,160, 1,094 and 1,142.

**OpenGL.** Of the 143 functions of the shared table, the framework
lacks `glInvalidateFramebuffer`, `glGetGraphicsResetStatus` and
`glTexStorage2DMultisample`. `INVALID_ENUM`: the queries
`MAX_ELEMENT_INDEX`, `MAX_VARYING_COMPONENTS`, `CONTEXT_ROBUST_ACCESS`,
`RESET_NOTIFICATION_STRATEGY`, `ALIASED_POINT_SIZE_RANGE`; the formats
`LUMINANCE`, `ALPHA`, `LUMINANCE_ALPHA`; the hint `GENERATE_MIPMAP_HINT`;
the capability `PRIMITIVE_RESTART_FIXED_INDEX`. `glLineWidth(2)` gives
`INVALID_VALUE`. Limits, software and accelerated: texture size 16,384;
3D size and layers 16,384 and 2,048; samples 16 and 4 (sample counts
16, 9, 4 and 4, 2; integer formats 1); 16 vertex attributes; 16 texture
units per stage, 80 in all; 8 draw buffers; point sizes up to 8,191 and
64. `glDrawArrays` ignores the restart index; an indexed draw follows
`glPrimitiveRestartIndex`. An out-of-range `glDrawArrays` crashes the
software renderer. `glGetBufferSubData` of 600 KB takes 0.012 ms.
`#version 300 es` is refused; `#version 410 core` compiles with
precision qualifiers.

**Chrome 159 on this Mac**, vertex ranges: `INVALID_OPERATION` and no
drawing for `drawArrays` one past the end, a first vertex past the end,
an offset past the end, an index past the end, an instanced attribute
with too many instances, and a buffer without storage. No error for an
enabled attribute that the program does not use, for a stride that
passes the end after the last element, for restart indices only, and
for a divisor in `drawArrays`.

**Sockets.** A socket sent with `SCM_RIGHTS` whose sender closes its
copy before the receive: 1,546 of 3,000 read the end of the stream at
once (8 threads: 14,316 of 16,000). With the sender's copy open until
the receive: 0 of 16,000. Shared memory descriptors that are sent and
closed at once: 0 of 3,000 lost. One `sendmsg` passes at most 254
descriptors (255: `EINVAL`). A cut control message (32 descriptors sent,
room for 4): `MSG_CTRUNC`, a control length of 28, `cmsg_len` 140 (the
full length), and all 32 descriptors open in the receiver.

**Apple's GLSL compiler.** The process ends on an empty statement
directly in a `switch` (both renderers) and on an empty block there
(accelerated). A `continue` in a `switch` in a loop compiles and does
not link (empty log). Unknown in GLSL 4.10: `gl_MaxVertexOutputVectors`,
`gl_MaxFragmentInputVectors`, `gl_MinProgramTexelOffset`,
`gl_MaxProgramTexelOffset`. An `invariant` output needs an `invariant`
input. The recorded shaders (1,487 shaders, 467 programs) in GLSL ES
3.00 with only the version line changed: 2 shaders end the compiler, 4
programs do not link, 2 pass the limit of 16 samplers; in the dialect:
only the 2 sampler cases fail, on both renderers. The pack helpers
against a reference in C, 4,036 cases, both renderers: the half-float
helpers are exact; `packSnorm2x16` differs in 5 exact ties (GLSL `round`
rounds them away from zero, as the checker's folding does). Constant
expressions (86 shaders, each compared with Chrome by its pixel): Apple
refuses a call of a user function, `inverse` and (in an array size)
`determinant` as constant; a global constant from `inverse` of a `mat3`
or `mat4` ends the process on the accelerated renderer; with the folded
values 85 of 86 give Chrome's pixel on both renderers (`sqrt(-1.0)`,
undefined, differs). Nested functions that each call the one before
twice: 16 functions take 0.15 s (software) and 2.25 s (accelerated) for
the first compile; 20 take 1.1 s and more than 5 s.

**The bounds check.** 20,000 vertex array objects with a deleted buffer
each, then all deletions: 0.17 s in all (driver test; the bound is 5 s).
The voxel game on the software renderer, a sample of the GPU process
over 5 s (3,487 samples of the main thread): 3,463 in the driver's
`glDrawElements`, 2 in the layer's check of the draws.

**Speed.** 500 rotating triangles with a depth test in a canvas of 2560 x
1600 (1280 x 800 at scale 2, antialias on), release build, accelerated
renderer: 60 frames a second headless (also with 200,000 triangles) with
20 % of a core for the GPU process and about 1 % for the browser; 58 to
60 in the window, with 19 % for the GPU process and 2.2 cores for the
browser. The frame clock limits the rate, not the GPU. 28 % of the GPU
process's main thread is the read-back of the frame into shared memory
(16 MB a frame); the browser's cost in the window is the CPU compositor.
**Update (2026-12-24):** the raster copies an image at its own size (since 2026-12-25 with the
original's `crates/paint/src/raster/image_fast.rs`, the same pixels as the sampler) in place of sampling it: the browser needs
0.6 cores in the window in place of 2.1, at 60 frames a second.
Software renderer, headless: 12 frames a second, one core. The voxel game
on the software renderer: about one frame a second (1280 x 720).

## Consequences

- The code of Linux is unchanged in behaviour. The macOS code is behind
  `cfg(target_os = "macos")`, in files of its own (`mac/` in each crate);
  the shared files carry the `cfg` attributes and the calls of the
  hooks. The dialect of `swb-glsl` is the one shared addition: one field
  of `Limits`, default GLSL ES 3.00.
- Every draw costs the layer a check: the attribute layouts are read
  from the driver for each draw. This is cheap next to the draw: on the
  voxel page the check is 2 of 3,487 samples of the GPU process.
- The crate `swb-gl-ffi` on macOS also serves the browser process (the
  mapping type, the creation of shared memory objects). It still loads
  the OpenGL framework only in the GPU process.
- The port depends on two measured properties of the macOS kernel that
  no document promises: the size of a shared memory object can be set
  once, and a socket in transit needs an open copy in its sender. The
  tests of `swb-gl-ffi` and `swb-gpu-ipc` check the first; the host
  tests of `swb-gpu-ipc` fail when the second is not handled.
