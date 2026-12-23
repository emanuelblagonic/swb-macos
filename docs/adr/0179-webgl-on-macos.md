# 0179. WebGL 2 on macOS

Date: 2026-12-24
Status: draft (phase 1: the crates `swb-gl-ffi`, `swb-gpu`, `swb-gpu-ipc`
and `swb-glsl`; the browser's side follows)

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
Apple M1 Max; the probes and their results are in the notes of the port,
`tmp/notes-webgl.md` at the time of this work). No source of another
browser, of ANGLE, of Mesa or of a game engine was read (ADR 0021).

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

### 2. Loading: at run time, with our own declarations

As on Linux (ADR 0060 section 8), nothing links against the driver. The
GPU process opens the framework with `libloading` and reads each function
by `dlsym` (the framework has no `eglGetProcAddress`: every function of
the core profile is an exported symbol). The browser process never loads
it.

The declarations are our own: the table of OpenGL ES functions of the
shared loader, six CGL functions, five more OpenGL functions, and
`proc_pid_rusage` of the system library. The declaration test compares
the OpenGL ES table with the Khronos extract (without the EGL and the
reset-status entries) and the macOS tables with their own extract
(`crates/gl-ffi/tests/data/macos-commands.txt`: `gl.xml` for the OpenGL
functions; the public SDK headers `OpenGL/OpenGL.h`, `CGLTypes.h` and
`libproc.h` for the others).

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
  context lives on. An enabled array that the program does not read is
  switched off for the draw, so the driver cannot read it either. This
  is what Chromium does on macOS, measured: `INVALID_OPERATION` and no
  drawing for a read outside a buffer, no error for an array that the
  program does not use.
- **Reads** go through the checked ranges of the shared layer
  (`SharedRange`, `BytesMut`), which do not depend on the driver.
- **Primitive restart.** OpenGL ES has a fixed restart index; OpenGL 4.1
  has `glPrimitiveRestartIndex`. The layer enables restart and sets the
  index of the index type before each indexed draw.
- **Formats.** `LUMINANCE`, `ALPHA` and `LUMINANCE_ALPHA` textures are
  `R8` and `RG8` textures with a swizzle. Unsized `RGB` and `RGBA` get
  the sized formats that OpenGL ES 3.0 names for them.
- **Limits.** `MAX_ELEMENT_INDEX`, `MAX_VARYING_COMPONENTS`,
  `ALIASED_POINT_SIZE_RANGE` and `MAX_SERVER_WAIT_TIMEOUT` come from
  other queries or are constants.
- **State of OpenGL ES that is always on:** `PROGRAM_POINT_SIZE`,
  `TEXTURE_CUBE_MAP_SEAMLESS`, `FRAMEBUFFER_SRGB`, and a vertex array
  object as the default one.
- **Calls that the core profile refuses:** a line width over 1 is 1;
  the hint `GENERATE_MIPMAP_HINT` is not passed on.
- **Robustness queries.** The contexts have no reset notification:
  `reset_status` is always "no reset", and the context information
  reports robust access, because the layer's check gives what the
  browser needs from it.

### 6. Shaders: the dialect GLSL 4.10 of `swb-glsl`

Apple's compiler takes no GLSL ES 3.00. The checker gets a dialect
(`swb_glsl::Dialect`, a field of `Limits`): `Es300` (the default, and
the text of Linux, unchanged) and `AppleGl410`. `Dialect::native()` is
the one of the system. `crates/glsl/src/emit/apple.rs` holds every
difference:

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
  linker refuses such a program.

With this dialect, the driver compiles each of the 1,487 shaders and
links each of the 467 programs of the recorded data that the checker
accepts within the driver's limits, on both renderers.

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
  still holds its control socket (`mac/channel.rs`).
- **A control message that the kernel cuts** opens every descriptor in
  the receiver but gives only the numbers of those that fit, and it
  leaves the full length in the header, which `rustix` trusts (a panic
  in a debug build). One `sendmsg` passes at most 254 descriptors, so the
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
as on Linux.

The process ends itself with `SIGKILL`, also for the test command
`TestCrash`: an abort would write a crash report for each end.

## Known differences

- A draw without a program in use gives `INVALID_OPERATION` in the core
  profile (OpenGL ES draws nothing without an error). The browser never
  sends such a draw.
- A blit from an sRGB buffer to a linear one copies the stored values
  (OpenGL ES converts).
- Textures with 32-bit float or depth formats are complete with `LINEAR`
  filters (in OpenGL ES 3.0 they are not).
- `copyTexSubImage` into an `ALPHA` texture (an `R8` texture here) copies
  the red channel.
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

## Consequences

- The code of Linux is unchanged in behaviour. The macOS code is behind
  `cfg(target_os = "macos")`, in files of its own (`mac/` in each crate);
  the shared files carry the `cfg` attributes and the calls of the
  hooks. The dialect of `swb-glsl` is the one shared addition: one field
  of `Limits`, default GLSL ES 3.00.
- Every draw costs the layer a check: the attribute layouts are read
  from the driver for each draw. This is cheap next to the draw; the
  voxel page is the measure (phase 2).
- The crate `swb-gl-ffi` on macOS also serves the browser process (the
  mapping type, the creation of shared memory objects). It still loads
  the OpenGL framework only in the GPU process.
- The port depends on two measured properties of the macOS kernel that
  no document promises: the size of a shared memory object can be set
  once, and a socket in transit needs an open copy in its sender. The
  tests of `swb-gl-ffi` and `swb-gpu-ipc` check the first; the host
  tests of `swb-gpu-ipc` fail when the second is not handled.
