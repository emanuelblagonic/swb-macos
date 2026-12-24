"""WebGL 1 through the binary (ADR 0180 section 6): one page that gives a WebGL 1 context with
its 11 extensions the calls that go past a limit of that version. The largest index of each
type is a vertex there (no primitive restart), so an index buffer can name vertices far past
the arrays; the extensions add instances, more draw buffers, depth textures and vertex array
objects. The case needs a build with the Cargo feature `webgl` (`Case.webgl`), as the cases of
`webgl.py`, and runs in real time. On macOS the context refuses a draw that reads past an
array at the call; on Linux the driver's robust buffer access keeps the reads in the buffer.
The page checks what is the same on both: the context stays and still draws."""

from swbtools.hostile_cases.core import FORBID, PAGE_CHECK_JS, Page, case, doc, real_run

GL1_JS = r"""
function canvas(w, h) {
  const c = document.createElement('canvas'); c.width = w; c.height = h;
  document.body.appendChild(c); return c;
}
function shader(gl, type, src) {
  const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s;
}
const VS1 = 'attribute vec2 a_p; attribute float a_i; varying float v;\n'
  + 'void main() { v = a_i; gl_Position = vec4(a_p, 0.0, 1.0); gl_PointSize = 1.0; }';
const FS1 = 'precision mediump float; uniform vec4 u_color; uniform sampler2D u_t;\n'
  + 'varying float v;\n'
  + 'void main() { gl_FragColor = u_color + 0.0 * texture2D(u_t, vec2(v)); }';
function program(gl) {
  const p = gl.createProgram();
  gl.attachShader(p, shader(gl, gl.VERTEX_SHADER, VS1));
  gl.attachShader(p, shader(gl, gl.FRAGMENT_SHADER, FS1));
  gl.bindAttribLocation(p, 0, 'a_p'); gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) fail('link: ' + gl.getProgramInfoLog(p));
  return p;
}
"""
"""The helpers of the page: a canvas in the document, and a program of GLSL ES 1.00 with the
position in attribute 0, one more attribute, a color and a sampler."""


@case(
    "A WebGL 1 context with its 11 extensions (ADR 0180 section 6): indices with the largest "
    "value of each type (a vertex without primitive restart) past arrays of 3 vertices, counts "
    "and offsets near 2^31 and 2^32, instances with an array of one element (2^31-1 of them on "
    "macOS, where the context refuses the draw at the call; 10,000 with robust buffer access), "
    "a texture that WebGL 1 does not sample on every unit with 300 draws, more color "
    "attachments and draw buffers than the limit, one depth texture at the three depth and "
    "stencil points, 3,000 vertex array objects with the bound one deleted, shaders that "
    "WebGL 1 refuses. No draw reads outside a buffer, the context stays and still draws",
    time_limit_s=40,
    rss_limit_mib=2048,
    swb_args=real_run(1500),
    expect_log="mse-ok webgl1-hostile",
    forbid_log=FORBID,
    webgl=True,
)
def webgl1_hostile_draws() -> Page:
    script = r"""
const c = canvas(16, 16);
let lost = 0;
c.addEventListener('webglcontextlost', () => lost++);
const gl = c.getContext('webgl');
check(gl && !(gl instanceof WebGL2RenderingContext), 'no WebGL 1 context');
const ext = {};
for (const n of gl.getSupportedExtensions()) ext[n] = gl.getExtension(n);
const p = program(gl); gl.useProgram(p);
gl.uniform4fv(gl.getUniformLocation(p, 'u_color'), [0, 1, 0, 1]);
const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b);
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
const errors = [];
const E = () => errors.push(gl.getError());
// 1. Indices: the largest value of a type is a vertex in WebGL 1.
const ib = gl.createBuffer(); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ib);
gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint8Array([0, 1, 255]), gl.STATIC_DRAW);
gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_BYTE, 0); E();
gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array([0, 1, 65535]), gl.STATIC_DRAW);
gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_SHORT, 0); E();
gl.drawElements(gl.TRIANGLES, 2147483647, gl.UNSIGNED_SHORT, 0); E();
gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_SHORT, 4294967294); E();
const wide = new Uint32Array([0, 1, 4294967295, 0, 1, 2147483648]);
gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, wide, gl.STATIC_DRAW);
gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_INT, 0); E();
gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_INT, 12); E();
// 2. Arrays past their buffers.
gl.drawArrays(gl.POINTS, 2147483646, 1); E();
gl.drawArrays(gl.POINTS, 3, 1000); E();
gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 252, 2147483640);
gl.drawArrays(gl.POINTS, 0, 3); E();
gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
// 3. Instances. With robust buffer access the draw runs: a count that ends.
const many = navigator.platform.startsWith('Mac') ? 2147483647 : 10000;
const ia = ext.ANGLE_instanced_arrays;
const one = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, one);
gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0.5]), gl.STATIC_DRAW);
const ai = gl.getAttribLocation(p, 'a_i');
gl.enableVertexAttribArray(ai); gl.vertexAttribPointer(ai, 1, gl.FLOAT, false, 0, 0);
ia.vertexAttribDivisorANGLE(ai, 1);
ia.drawArraysInstancedANGLE(gl.TRIANGLES, 0, 3, many); E();
ia.drawElementsInstancedANGLE(gl.TRIANGLES, 3, gl.UNSIGNED_INT, 0, many); E();
ia.vertexAttribDivisorANGLE(ai, 4294967295);
ia.drawArraysInstancedANGLE(gl.TRIANGLES, 0, 3, 5); E();
ia.vertexAttribDivisorANGLE(ai, 0); gl.disableVertexAttribArray(ai);
// 4. A texture that WebGL 1 does not sample on every unit.
const units = gl.getParameter(gl.MAX_COMBINED_TEXTURE_IMAGE_UNITS);
for (let u = 0; u < units; u++) {
  gl.activeTexture(gl.TEXTURE0 + u);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 3, 5, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  gl.bindTexture(gl.TEXTURE_CUBE_MAP, gl.createTexture());
}
const ut = gl.getUniformLocation(p, 'u_t');
for (let i = 0; i < 300; i++) { gl.uniform1i(ut, i % units); gl.drawArrays(gl.TRIANGLES, 0, 3); }
E();
gl.generateMipmap(gl.TEXTURE_2D); E();
gl.texImage2D(gl.TEXTURE_2D, 1, gl.RGBA, 3, 5, 0, gl.RGBA, gl.UNSIGNED_BYTE, null); E();
gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 16384, 16384, 0, gl.RGBA, gl.UNSIGNED_BYTE, null); E();
// 5. Draw buffers and a depth texture.
const db = ext.WEBGL_draw_buffers, dt = ext.WEBGL_depth_texture;
const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, f);
const n = gl.getParameter(db.MAX_COLOR_ATTACHMENTS_WEBGL);
const list = [];
for (let i = 0; i < n + 4; i++) {
  const t = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 4, 4, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  const point = db.COLOR_ATTACHMENT0_WEBGL + i;
  gl.framebufferTexture2D(gl.FRAMEBUFFER, point, gl.TEXTURE_2D, t, 0);
  list.push(point);
}
E();
db.drawBuffersWEBGL(list); E();
db.drawBuffersWEBGL(list.slice(0, n)); E();
db.drawBuffersWEBGL(list.slice(0, n).reverse()); E();
const d = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, d);
gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_STENCIL, 4, 4, 0, gl.DEPTH_STENCIL,
  dt.UNSIGNED_INT_24_8_WEBGL, null);
for (const point of [gl.DEPTH_ATTACHMENT, gl.DEPTH_STENCIL_ATTACHMENT, gl.STENCIL_ATTACHMENT]) {
  gl.framebufferTexture2D(gl.FRAMEBUFFER, point, gl.TEXTURE_2D, d, 0);
}
const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
check(status === gl.FRAMEBUFFER_UNSUPPORTED, 'status ' + status);
gl.drawArrays(gl.TRIANGLES, 0, 3); E();
gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4)); E();
check(errors.slice(-2).join() === '1286,1286', 'framebuffer ' + errors.slice(-2));
gl.bindFramebuffer(gl.FRAMEBUFFER, null);
// 6. Vertex array objects.
const vo = ext.OES_vertex_array_object;
let vaos = 0;
for (let i = 0; i < 3000; i++) {
  const v = vo.createVertexArrayOES();
  if (gl.getError() === 0) { vaos++; vo.bindVertexArrayOES(v); }
}
vo.deleteVertexArrayOES(gl.getParameter(vo.VERTEX_ARRAY_BINDING_OES));
check(gl.getParameter(vo.VERTEX_ARRAY_BINDING_OES) === null, 'a deleted vertex array is bound');
// 7. Shaders that WebGL 1 refuses.
const bad = [
  '#version 300 es\nvoid main() {}',
  'void main() { for (int i = 0; i < 10; ) { i++; } }',
  'precision mediump float; uniform int n; void main() { for (int i = 0; i < n; i++) {} }',
  'precision mediump float;\n#extension GL_OES_standard_derivatives : disable\nvoid main() {}',
  'precision mediump float; void main() { while (true) {} }',
];
let compiled = 0;
for (const src of bad) {
  const s = shader(gl, gl.FRAGMENT_SHADER, src);
  if (gl.getShaderParameter(s, gl.COMPILE_STATUS)) compiled++;
}
check(compiled === 0, 'compiled ' + compiled);
while (gl.getError()) {}
// The context still draws: the default vertex array, a texture that WebGL 1 samples.
gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
gl.uniform1i(ut, 0);
gl.drawArrays(gl.TRIANGLES, 0, 3);
const end = gl.getError();
const px = new Uint8Array(4);
gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, px);
setTimeout(() => {
  check(!gl.isContextLost() && lost === 0, 'lost');
  check(end === 0 && px[1] === 255 && px[0] === 0, 'end ' + end + ' ' + Array.from(px));
  const seen = {errors, status, vaos, px: Array.from(px)};
  W('mse-ok webgl1-hostile ' + JSON.stringify(seen));
}, 500);
"""
    return Page(doc(f"<script>{PAGE_CHECK_JS}{GL1_JS}{script}</script>"))
