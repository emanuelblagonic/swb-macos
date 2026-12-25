"""WebGL 2 through the binary (ADR 0060 sections 5, 6 and 11): buffers and textures
past the memory limits, 1,000 contexts, a draw of 2^31-1 vertices, an endless shader, many
programs, a context lost and restored in a loop, resizes in a loop. The cases need a build with
the Cargo feature `webgl` (`Case.webgl`: a binary without it skips them; `just hostile-webgl`); the
runner gives swb the environment of llvmpipe (Mesa's EGL vendor file, `LIBGL_ALWAYS_SOFTWARE`, two
llvmpipe threads), so the GPU process never runs on a GPU, and counts the GPU process's memory with
swb's. The cases with a shader or a draw that does not end use a deadline of 1.5 s
(`SWB_GPU_DEADLINE_MS`) and a canvas of 16 x 16. They run in real time (`--settle-ms`): the
deadline is real time. Each page calls `console.warn` with `mse-ok NAME ...` from its last step
and with `mse-fail ...` when a count is not what the ADR says (the runner forbids that text). The
marker text is shared with the media cases (`PAGE_CHECK_JS` in `core.py`)."""

from swbtools.hostile_cases.core import FORBID, PAGE_CHECK_JS, Page, case, doc, real_run

DEADLINE = (("SWB_GPU_DEADLINE_MS", "1500"),)
"""The deadline of the GPU process's replies in the cases with a draw that does not end."""

GL_JS = r"""
const MiB = 1 << 20;
function canvas(w, h) {
  const c = document.createElement('canvas'); c.width = w; c.height = h;
  document.body.appendChild(c); return c;
}
function shader(gl, type, src) {
  const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s;
}
const VS = '#version 300 es\nin vec2 a_p;\n'
  + 'void main() { gl_Position = vec4(a_p, 0.0, 1.0); gl_PointSize = 1.0; }';
const FRAGMENT = '#version 300 es\nprecision highp float;\nout vec4 color;\n';
const FS = FRAGMENT + 'uniform vec4 u_color;\nvoid main() { color = u_color; }';
const ENDLESS = FRAGMENT + 'uniform float u_stop;\nvoid main() { float x = 0.0; '
  + 'for (;;) { x += 1.0; if (x < u_stop) { break; } } color = vec4(x); }';
function program(gl, fs) {
  const p = gl.createProgram();
  gl.attachShader(p, shader(gl, gl.VERTEX_SHADER, VS));
  gl.attachShader(p, shader(gl, gl.FRAGMENT_SHADER, fs || FS));
  gl.bindAttribLocation(p, 0, 'a_p'); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) fail('link: ' + gl.getProgramInfoLog(p));
  return p;
}
function quad(gl) {
  const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b);
  const corners = [-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1];
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(corners), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  return b;
}
function fill(gl, rgba) {
  const p = program(gl); quad(gl); gl.useProgram(p);
  gl.uniform4fv(gl.getUniformLocation(p, 'u_color'), rgba); gl.drawArrays(gl.TRIANGLES, 0, 6);
}
function endless(gl) {
  const p = program(gl, ENDLESS); quad(gl); gl.useProgram(p);
  gl.uniform1f(gl.getUniformLocation(p, 'u_stop'), -1); gl.drawArrays(gl.TRIANGLES, 0, 6);
}
function pixel(gl) {
  const px = new Uint8Array(4);
  gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, px);
  return Array.from(px);
}
"""
"""The helpers of the pages: a canvas in the document, a program (a color, or the endless loop of
`crates/engine/tests/webgl.rs` with `u_stop` -1), a quad in attribute 0, `fill` and `endless`
draws, `pixel` (`readPixels` of the corner)."""


def gl_page(script: str) -> Page:
    """A page that runs `script` after the helpers (`PAGE_CHECK_JS`, `GL_JS`)."""
    return Page(doc(f"<script>{PAGE_CHECK_JS}{GL_JS}{script}</script>"))


@case(
    "Buffers past the memory limit (ADR 0060 section 6: 1 GiB for the contexts of a page): 24 "
    "buffers of 64 MiB (`bufferData` with a size) in one context; 15 fit next to the drawing "
    "buffer, the others give OUT_OF_MEMORY with one warning; then 40 `bufferData` of a 16 MiB "
    "array that replace one buffer's data (the copies cross the transfer area); after the "
    "buffers are deleted the same 15 fit again and the context still draws",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=real_run(1000),
    expect_log=("would hold more than the limit", "mse-ok webgl-buffers"),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_buffers_past_the_memory_limit() -> Page:
    return gl_page(r"""
const gl = canvas(16, 16).getContext('webgl2');
check(gl, 'no context');
const round = () => {
  const made = [];
  let oom = 0;
  for (let i = 0; i < 24; i++) {
    const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b);
    gl.bufferData(gl.ARRAY_BUFFER, 64 * MiB, gl.STATIC_DRAW);
    const e = gl.getError();
    if (e === 0) made.push(b);
    else if (e === gl.OUT_OF_MEMORY) { oom++; gl.deleteBuffer(b); }
    else fail('error ' + e);
  }
  return [made, oom];
};
const [made, oom] = round();
check(made.length >= 12 && made.length <= 16 && made.length + oom === 24,
  'first round ' + made.length + ' ' + oom);
const data = new Uint8Array(16 * MiB);
const one = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, one);
let copies = 0;
for (let i = 0; i < 40; i++) {
  data[i] = i;
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
  if (gl.getError() === 0) copies++;
}
gl.deleteBuffer(one);
for (const b of made) gl.deleteBuffer(b);
const [again, oom2] = round();
check(again.length === made.length, 'second round ' + again.length + ' ' + oom2);
for (const b of again) gl.deleteBuffer(b);
fill(gl, [0, 1, 0, 1]);
const px = pixel(gl);
check(px[1] === 255 && gl.getError() === 0, 'draw ' + px);
const counts = {made: made.length, oom, copies, again: again.length, px};
W('mse-ok webgl-buffers ' + JSON.stringify(counts));
""")


@case(
    "Textures past the memory limit (ADR 0060 section 6): `texStorage2D` of 8192 x 8192 RGBA8 "
    "(256 MiB each) until the page's 1 GiB is full, a 16384 x 16384 RGBA32F texture (4 GiB) and "
    "a 2048 x 2048 x 2048 RGBA8 array (32 GiB): OUT_OF_MEMORY without a driver allocation; the "
    "context still draws",
    time_limit_s=30,
    rss_limit_mib=2048,
    swb_args=real_run(1000),
    expect_log=("would hold more than the limit", "mse-ok webgl-textures"),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_textures_past_the_memory_limit() -> Page:
    return gl_page(r"""
const gl = canvas(16, 16).getContext('webgl2');
check(gl, 'no context');
let made = 0, oom = 0;
for (let i = 0; i < 6; i++) {
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, 8192, 8192);
  const e = gl.getError();
  if (e === 0) made++; else if (e === gl.OUT_OF_MEMORY) oom++; else fail('error ' + e);
}
check(made >= 2 && made <= 4 && made + oom === 6, 'textures ' + made + ' ' + oom);
const big = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, big);
gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, 16384, 16384);
const e1 = gl.getError();
const arr = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D_ARRAY, arr);
gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, gl.RGBA8, 2048, 2048, 2048);
const e2 = gl.getError();
check(e1 === gl.OUT_OF_MEMORY && e2 === gl.OUT_OF_MEMORY, 'large ' + e1 + ' ' + e2);
gl.bindTexture(gl.TEXTURE_2D, null);
fill(gl, [0, 1, 0, 1]);
const px = pixel(gl);
check(px[1] === 255 && gl.getError() === 0, 'draw ' + px);
W('mse-ok webgl-textures ' + JSON.stringify({made, oom, e1, e2, px}));
""")


@case(
    "Texture uploads with hostile arguments (ADR 0060 sections 2 and 8): sizes of "
    "2^31-1 and past the limits, a 16384 x 16384 RGBA32F image (4 GiB: OUT_OF_MEMORY), unpack "
    "parameters near 2^31 with small views and with `null`, offsets near 2^31 in sub uploads and "
    "copies, image sources in every state (no `src`, loading, broken, loaded, a canvas of 0 x 0, "
    "a WebGL canvas, an `ImageData`, a video), an upload of 64 MiB and 16 KiB in parts; no "
    "crash, the errors of the rules, the uploaded corner reads back and the context still draws",
    time_limit_s=30,
    rss_limit_mib=3072,
    swb_args=real_run(1000),
    expect_log=("mse-ok webgl-texture-uploads",),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_texture_uploads() -> Page:
    return gl_page(r"""
const gl = canvas(16, 16).getContext('webgl2');
check(gl, 'no context');
const T = gl.TEXTURE_2D, A = gl.TEXTURE_2D_ARRAY, R = gl.RGBA, U = gl.UNSIGNED_BYTE;
const BIG = 2147483647;
const errors = [];
const e = (f) => {
  try { f(); } catch (x) { errors.push('throw ' + x.name); return; }
  errors.push(gl.getError());
};
const t = gl.createTexture(); gl.bindTexture(T, t);
const a = gl.createTexture(); gl.bindTexture(A, a);
e(() => gl.texImage2D(T, 0, R, BIG, BIG, 0, R, U, null));
e(() => gl.texImage2D(T, 0, gl.RGBA32F, 16384, 16384, 0, R, gl.FLOAT, null));
e(() => gl.texImage3D(A, 0, R, BIG, 1, BIG, 0, R, U, null));
const params = [gl.UNPACK_ROW_LENGTH, gl.UNPACK_SKIP_ROWS, gl.UNPACK_SKIP_PIXELS,
  gl.UNPACK_IMAGE_HEIGHT, gl.UNPACK_SKIP_IMAGES];
for (const name of params) {
  const value = BIG;
  gl.pixelStorei(name, value);
  e(() => gl.texImage2D(T, 0, R, 2, 2, 0, R, U, new Uint8Array(64)));
  e(() => gl.texImage2D(T, 0, R, 2, 2, 0, R, U, null));
  e(() => gl.texImage3D(A, 0, R, 2, 2, 2, 0, R, U, new Uint8Array(64)));
  e(() => gl.texImage3D(A, 0, R, 2, 2, 2, 0, R, U, null));
  e(() => gl.texSubImage3D(A, 0, 0, 0, 0, 1, 1, 1, R, U, new Uint8Array(64)));
  gl.pixelStorei(name, 0);
}
gl.texImage2D(T, 0, R, 4, 4, 0, R, U, null);
e(() => gl.texSubImage2D(T, 0, BIG, BIG, 1, 1, R, U, new Uint8Array(4)));
e(() => gl.texSubImage2D(T, 0, 3, 3, BIG, BIG, R, U, new Uint8Array(4)));
e(() => gl.copyTexImage2D(T, 0, R, BIG, BIG, 4, 4, 0));
e(() => gl.copyTexImage2D(T, 0, R, -BIG, -BIG, 4, 4, 0));
e(() => gl.copyTexSubImage2D(T, 0, 0, 0, -BIG, BIG, 4, 4));
e(() => gl.copyTexSubImage3D(A, 0, 0, 0, BIG, 0, 0, 1, 1));
const add = (i) => document.body.appendChild(i);
const sources = [add(new Image()), add(new Image()), add(new Image()), canvas(0, 0),
  canvas(3, 3), new ImageData(1, 1), add(document.createElement('video'))];
sources[1].src = 'data:image/png;base64,' + 'A'.repeat(100);
sources[2].src = 'data:image/png;base64,AAAA';
const webgl = canvas(2, 2).getContext('webgl2', {preserveDrawingBuffer: true});
webgl.clearColor(0, 0, 1, 1); webgl.clear(webgl.COLOR_BUFFER_BIT);
sources.push(webgl.canvas);
setTimeout(() => {
  for (const source of sources) {
    e(() => gl.texImage2D(T, 0, R, R, U, source));
    e(() => gl.texImage2D(T, 0, R, 2, 2, 0, R, U, source));
    e(() => gl.texSubImage2D(T, 0, 0, 0, R, U, source));
    e(() => gl.texImage3D(A, 0, R, 1, 1, 2, 0, R, U, source));
  }
  const w = 4096, h = 4097;
  const data = new Uint8Array(w * h * 4);
  data.fill(200, (h - 1) * w * 4);
  const big = gl.createTexture(); gl.bindTexture(T, big);
  gl.texImage2D(T, 0, gl.RGBA8, w, h, 0, R, U, data);
  const e3 = gl.getError();
  const fb = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, T, big, 0);
  const px = new Uint8Array(4); gl.readPixels(w - 1, h - 1, 1, 1, R, U, px);
  check(e3 === 0 && px[0] === 200, 'large upload ' + e3 + ' ' + Array.from(px));
  gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.deleteFramebuffer(fb); gl.deleteTexture(big);
  gl.bindTexture(T, null);
  fill(gl, [0, 1, 0, 1]);
  const drawn = pixel(gl);
  check(drawn[1] === 255 && gl.getError() === 0, 'draw ' + drawn);
  check(errors.every((x) => typeof x === 'number'), 'errors ' + errors);
  W('mse-ok webgl-texture-uploads ' + JSON.stringify({errors, drawn}));
}, 300);
""")


@case(
    "Renderbuffers, blits, queries and syncs with hostile arguments (ADR 0060 "
    "sections 2, 3 and 6): renderbuffers of 4 GiB and 1 GiB (OUT_OF_MEMORY without a driver "
    "allocation), 2^31-1 samples, a 256 MiB multisampled renderbuffer that the GPU process "
    "clears; blits with rectangles of 2^31-1 and -2^31 (INVALID_VALUE where a span does not fit "
    "an int, else the driver clips), also from the multisampled drawing buffer; 70,000 queries "
    "(the cap of 65,536 gives OUT_OF_MEMORY), one query ended 2,000 times in a task, a query "
    "left active, an active query deleted, 100,000 sync objects; a renderbuffer deleted while "
    "attached to a framebuffer that is not bound; the results come in a later task and the "
    "context still draws",
    time_limit_s=30,
    rss_limit_mib=3072,
    swb_args=real_run(5000),
    expect_log=("would hold more than the limit", "mse-ok webgl-framebuffers"),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_framebuffers_and_queries() -> Page:
    return gl_page(r"""
const gl = canvas(16, 16).getContext('webgl2');
check(gl, 'no context');
const RB = gl.RENDERBUFFER, F = gl.FRAMEBUFFER, C0 = gl.COLOR_ATTACHMENT0;
const BIG = 2147483647, MIN = -2147483648;
const errors = [];
const e = (f) => {
  try { f(); } catch (x) { errors.push('throw ' + x.name); return; }
  errors.push(gl.getError());
};
const rb = gl.createRenderbuffer(); gl.bindRenderbuffer(RB, rb);
e(() => gl.renderbufferStorage(RB, gl.RGBA32UI, 16384, 16384));
e(() => gl.renderbufferStorageMultisample(RB, 4, gl.RGBA8, 16384, 16384));
e(() => gl.renderbufferStorageMultisample(RB, 4, gl.RGBA8, 8192, 8192));
e(() => gl.renderbufferStorageMultisample(RB, BIG, gl.RGBA8, 4, 4));
e(() => gl.renderbufferStorage(RB, gl.RGBA8, BIG, BIG));
check(errors.slice(0, 5).join() === [gl.OUT_OF_MEMORY, gl.OUT_OF_MEMORY, gl.OUT_OF_MEMORY,
  gl.INVALID_OPERATION, gl.INVALID_VALUE].join(), 'storage ' + errors);
gl.renderbufferStorageMultisample(RB, 4, gl.RGBA8, 4096, 4096);
const fb = gl.createFramebuffer(); gl.bindFramebuffer(F, fb);
gl.framebufferRenderbuffer(F, C0, RB, rb);
check(gl.checkFramebufferStatus(F) === gl.FRAMEBUFFER_COMPLETE, 'complete');
gl.clearColor(0, 0, 1, 1); gl.clear(gl.COLOR_BUFFER_BIT);
const out = gl.createRenderbuffer(); gl.bindRenderbuffer(RB, out);
gl.renderbufferStorage(RB, gl.RGBA8, 4096, 4096);
const fb2 = gl.createFramebuffer(); gl.bindFramebuffer(F, fb2);
gl.framebufferRenderbuffer(F, C0, RB, out);
gl.bindFramebuffer(gl.READ_FRAMEBUFFER, fb);
e(() => gl.blitFramebuffer(0, 0, 4096, 4096, 0, 0, 4096, 4096, gl.COLOR_BUFFER_BIT, gl.NEAREST));
e(() => gl.blitFramebuffer(MIN, MIN, BIG, BIG, 0, 0, 16, 16, gl.COLOR_BUFFER_BIT, gl.NEAREST));
e(() => gl.blitFramebuffer(0, 0, 16, 16, MIN, 0, BIG, 16, gl.COLOR_BUFFER_BIT, gl.NEAREST));
const rect = [[0, 0, BIG, BIG], [BIG, BIG, 0, 0], [-1000000, -1000000, 1000000, 1000000]];
gl.bindFramebuffer(gl.READ_FRAMEBUFFER, fb2);
gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
for (const r of rect) {
  e(() => gl.blitFramebuffer(...r, 0, 0, 16, 16, gl.COLOR_BUFFER_BIT, gl.NEAREST));
  e(() => gl.blitFramebuffer(0, 0, 16, 16, ...r, gl.COLOR_BUFFER_BIT, gl.LINEAR));
}
gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null);
gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fb2);
e(() => gl.blitFramebuffer(0, 0, BIG, BIG, 0, 0, BIG, BIG, gl.COLOR_BUFFER_BIT, gl.NEAREST));
gl.bindFramebuffer(F, null);
gl.deleteRenderbuffer(out);
gl.bindFramebuffer(F, fb2);
check(gl.getFramebufferAttachmentParameter(F, C0, gl.FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE) === RB,
  'kept');
gl.bindFramebuffer(F, null);
let made = 0, capped = 0;
const queries = [];
for (let i = 0; i < 70000; i++) {
  queries.push(gl.createQuery());
  if (gl.getError() === gl.OUT_OF_MEMORY) capped++; else made++;
}
check(made === 65536 && capped === 4464, 'queries ' + made + ' ' + capped);
const q = queries[0], left = queries[1], dropped = queries[2];
for (let i = 0; i < 2000; i++) {
  gl.beginQuery(gl.ANY_SAMPLES_PASSED, q); gl.endQuery(gl.ANY_SAMPLES_PASSED);
}
for (let i = 3; i < 65536; i++) gl.deleteQuery(queries[i]);
gl.beginQuery(gl.ANY_SAMPLES_PASSED_CONSERVATIVE, dropped);
gl.deleteQuery(dropped);
gl.beginQuery(gl.TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN, left);
const syncs = [];
for (let i = 0; i < 100000; i++) syncs.push(gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0));
check(gl.getError() === 0, 'syncs');
check(gl.getQueryParameter(q, gl.QUERY_RESULT_AVAILABLE) === false, 'same task');
let tries = 0;
const later = () => {
  const available = gl.getQueryParameter(q, gl.QUERY_RESULT_AVAILABLE);
  const status = gl.getSyncParameter(syncs[99999], gl.SYNC_STATUS);
  if ((!available || status !== gl.SIGNALED) && ++tries < 40) { setTimeout(later, 100); return; }
  check(available === true && status === gl.SIGNALED, 'later ' + available + ' ' + status);
  check(gl.getQuery(gl.TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN, gl.CURRENT_QUERY) === left,
    'left active');
  gl.endQuery(gl.TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN);
  for (const s of syncs) gl.deleteSync(s);
  fill(gl, [0, 1, 0, 1]);
  const px = pixel(gl);
  check(px[1] === 255 && gl.getError() === 0, 'draw ' + px);
  check(errors.every((x) => typeof x === 'number'), 'errors ' + errors);
  W('mse-ok webgl-framebuffers ' + JSON.stringify({errors, made, capped, tries, px}));
};
setTimeout(later, 0);
""")


@case(
    "1,000 contexts on 1,000 canvases in one task (ADR 0060 section 6: 16 live contexts per "
    "page; the 17th loses the oldest, which is not restored): every `getContext` gives a "
    "context, 984 are lost, the last 16 live and draw; the `webglcontextlost` events come in "
    "later tasks, their handlers call `preventDefault` (no restore follows)",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=real_run(3000),
    expect_log=("more than 16 contexts", "mse-ok webgl-1000-contexts"),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_1000_contexts() -> Page:
    return gl_page(r"""
const all = [];
let lost = 0, restored = 0;
for (let i = 0; i < 1000; i++) {
  const c = document.createElement('canvas'); c.width = 8; c.height = 8;
  c.addEventListener('webglcontextlost', (e) => { lost++; e.preventDefault(); });
  c.addEventListener('webglcontextrestored', () => restored++);
  const gl = c.getContext('webgl2');
  if (!gl) { fail('no context at ' + i); break; }
  all.push(gl);
}
const live = all.filter((gl) => !gl.isContextLost());
check(live.length === 16 && all[999] === live[15], 'live ' + live.length);
fill(live[15], [0, 1, 0, 1]);
const px = pixel(live[15]);
check(px[1] === 255, 'draw ' + px);
setTimeout(() => {
  check(lost === 984 && restored === 0, 'events ' + lost + ' ' + restored);
  W('mse-ok webgl-1000-contexts ' + JSON.stringify({lost, restored, px}));
}, 1500);
""")


@case(
    "A draw of 2^31-1 vertices (ADR 0060 section 6: no limit on the count of a draw; robust "
    "buffer access keeps the reads in a buffer of 3 vertices) on a canvas of 16 x 16 with a "
    "deadline of 1.5 s: `drawArrays(POINTS, 0, 2^31-1)` gives no error; if the GPU process does "
    "not finish it in time, the deadline ends the process and the context is lost and "
    "restored. On macOS, which has no robust buffer access, the context refuses the draw at the "
    "call with INVALID_OPERATION (ADR 0180 section 6). An indexed draw of 2^31-1 indices past "
    "its index buffer is INVALID_OPERATION and draws nothing. The page goes on (its timer runs)",
    time_limit_s=30,
    rss_limit_mib=3584,
    swb_args=real_run(6000),
    expect_log="mse-ok webgl-draw-2-31",
    forbid_log=FORBID,
    webgl=True,
    env=DEADLINE,
)
def webgl_draw_of_2_31_vertices() -> Page:
    return gl_page(r"""
const c = canvas(16, 16);
let lost = 0, restored = 0;
c.addEventListener('webglcontextlost', (e) => { lost++; e.preventDefault(); });
c.addEventListener('webglcontextrestored', () => restored++);
const gl = c.getContext('webgl2');
check(gl, 'no context');
const p = program(gl); gl.useProgram(p);
gl.uniform4fv(gl.getUniformLocation(p, 'u_color'), [1, 0, 0, 1]);
const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b);
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 0.5, 0.5, -0.5, 0.5]), gl.STATIC_DRAW);
gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
const ib = gl.createBuffer(); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ib);
gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array([0, 1, 2]), gl.STATIC_DRAW);
gl.drawElements(gl.TRIANGLES, 2147483647, gl.UNSIGNED_INT, 0);
const e1 = gl.getError();
gl.drawArrays(gl.POINTS, 0, 2147483647);
const e2 = gl.getError();
const past = navigator.platform.startsWith('Mac') ? gl.INVALID_OPERATION : 0;
check(e1 === gl.INVALID_OPERATION && e2 === past, 'errors ' + e1 + ' ' + e2);
setTimeout(() => {
  check(lost === restored, 'events ' + lost + ' ' + restored);
  const seen = {e1, e2, lost, restored, contextLost: gl.isContextLost()};
  W('mse-ok webgl-draw-2-31 ' + JSON.stringify(seen));
}, 5000);
""")


@case(
    "A fragment shader that does not end (the loop of `crates/engine/tests/webgl.rs`) on a "
    "canvas of 16 x 16 with a deadline of 1.5 s (ADR 0060 section 5): the GPU process is "
    "killed, the context is lost (`webglcontextlost`), the page cancels the event and gets the "
    "context back on a new GPU process (`webglcontextrestored`), and draws there; the page goes "
    "on",
    time_limit_s=30,
    rss_limit_mib=1024,
    swb_args=real_run(6000),
    expect_log=("the GPU process ended", "mse-ok webgl-endless-shader"),
    forbid_log=FORBID,
    webgl=True,
    env=DEADLINE,
)
def webgl_endless_shader() -> Page:
    return gl_page(r"""
const c = canvas(16, 16);
const log = [];
c.addEventListener('webglcontextlost', (e) => { log.push('lost'); e.preventDefault(); });
c.addEventListener('webglcontextrestored', () => {
  log.push('restored'); fill(gl, [0, 1, 0, 1]); log.push(pixel(gl));
});
const gl = c.getContext('webgl2');
check(gl, 'no context');
endless(gl);
check(gl.getError() === 0, 'draw error');
setTimeout(() => {
  check(log.length === 3 && log[0] === 'lost' && log[1] === 'restored' && log[2][1] === 255,
    'log ' + JSON.stringify(log));
  W('mse-ok webgl-endless-shader ' + JSON.stringify(log));
}, 5000);
""")


@case(
    "A context lost and restored in a loop (ADR 0060 section 5, blame and limits): each "
    "`webglcontextrestored` draws the endless shader again (16 x 16, a deadline of 1.5 s), and "
    "each `webglcontextlost` cancels; the page is blamed for each end of the GPU process, and "
    "after 3 blames its context is not restored and `getContext('webgl2')` gives `null`. The "
    "page goes on (its timer runs)",
    time_limit_s=40,
    rss_limit_mib=1024,
    swb_args=real_run(12000),
    expect_log=("blamed for an end of the GPU process (3 of 3)", "mse-ok webgl-loss-loop"),
    forbid_log=FORBID,
    webgl=True,
    env=DEADLINE,
)
def webgl_lost_and_restored_in_a_loop() -> Page:
    return gl_page(r"""
const c = canvas(16, 16);
let lost = 0, restored = 0;
c.addEventListener('webglcontextlost', (e) => { lost++; e.preventDefault(); });
c.addEventListener('webglcontextrestored', () => { restored++; endless(gl); });
const gl = c.getContext('webgl2');
check(gl, 'no context');
endless(gl);
setTimeout(() => {
  const other = canvas(16, 16).getContext('webgl2');
  check(lost === 3 && restored === 2 && gl.isContextLost() && other === null,
    'loop ' + JSON.stringify({lost, restored, other: other === null}));
  W('mse-ok webgl-loss-loop ' + JSON.stringify({lost, restored, otherNull: other === null}));
}, 11000);
""")


@case(
    "Many programs and shaders (ADR 0060 section 6: 4,096 shaders and 1,024 programs per "
    "context): 1,100 programs linked from two shaders (the checker in the browser, the "
    "driver's link in the GPU process) and 4,200 shaders; the objects past the caps are "
    "invalidated objects with OUT_OF_MEMORY and one warning; the context still draws",
    time_limit_s=40,
    rss_limit_mib=1536,
    swb_args=real_run(1000),
    expect_log=("objects of a kind", "mse-ok webgl-many-programs"),
    forbid_log=FORBID,
    webgl=True,
)
def webgl_many_programs() -> Page:
    return gl_page(r"""
const gl = canvas(16, 16).getContext('webgl2');
check(gl, 'no context');
const vs = shader(gl, gl.VERTEX_SHADER, VS), fs = shader(gl, gl.FRAGMENT_SHADER, FS);
let linked = 0, oom = 0;
for (let i = 0; i < 1100; i++) {
  const p = gl.createProgram();
  if (gl.getError() === gl.OUT_OF_MEMORY) { oom++; continue; }
  gl.attachShader(p, vs); gl.attachShader(p, fs); gl.linkProgram(p);
  if (gl.getProgramParameter(p, gl.LINK_STATUS)) linked++;
}
check(linked === 1024 && oom === 76, 'programs ' + linked + ' ' + oom);
let shaders = 2, soom = 0;
for (let i = 0; i < 4200; i++) {
  gl.createShader(gl.FRAGMENT_SHADER);
  if (gl.getError() === gl.OUT_OF_MEMORY) soom++; else shaders++;
}
check(shaders === 4096 && soom === 106, 'shaders ' + shaders + ' ' + soom);
setTimeout(() => {
  check(!gl.isContextLost(), 'lost');
  const counts = {linked, oom, shaders, soom, lost: gl.isContextLost()};
  W('mse-ok webgl-many-programs ' + JSON.stringify(counts));
}, 500);
""")


@case(
    "Resizes in a loop (ADR 0060 section 4, the resize and the memory rule): 300 resizes of one "
    "canvas between 4096 x 4096, 16 x 16 and 1 x 1 in one task (the GPU process gets the last "
    "size only, at the next draw), then 20 tasks that set 20000 x 20000 (clamped to 16384 and "
    "by the page's memory) or 64 x 32, draw and present, and set the width to its own value "
    "(no resize); the context stays, draws at its last size, and the drawing buffer's size "
    "follows the rules",
    time_limit_s=40,
    rss_limit_mib=3072,
    swb_args=real_run(15000),
    expect_log="mse-ok webgl-resizes",
    forbid_log=FORBID,
    webgl=True,
)
def webgl_resizes_in_a_loop() -> Page:
    return gl_page(r"""
const c = canvas(16, 16);
const gl = c.getContext('webgl2');
check(gl, 'no context');
const sizes = [4096, 16, 1];
for (let i = 0; i < 300; i++) { const s = sizes[i % 3]; c.width = s; c.height = s; }
check(gl.drawingBufferWidth === 1 && !gl.isContextLost(), 'one task ' + gl.drawingBufferWidth);
const p = program(gl); quad(gl); gl.useProgram(p);
gl.uniform4fv(gl.getUniformLocation(p, 'u_color'), [0, 1, 0, 1]);
let n = 0;
const seen = [];
const step = () => {
  if (gl.isContextLost()) { fail('lost at step ' + n); return; }
  if (n % 2) { c.width = 20000; c.height = 20000; } else { c.width = 64; c.height = 32; }
  c.width = c.width;
  gl.viewport(0, 0, 1, 1);
  gl.drawArrays(gl.TRIANGLES, 0, 6);
  seen.push([gl.drawingBufferWidth, gl.drawingBufferHeight]);
  n++;
  if (n < 20) { setTimeout(step, 0); return; }
  const px = pixel(gl);
  check(px[1] === 255 && gl.getError() === 0, 'end ' + px + ' ' + gl.getError());
  check(seen[0][0] === 64 && seen[1][0] > 1000 && seen[1][0] <= 16384,
    'sizes ' + JSON.stringify(seen.slice(0, 2)));
  W('mse-ok webgl-resizes ' + JSON.stringify({first: seen[0], big: seen[1], px}));
};
step();
""")
