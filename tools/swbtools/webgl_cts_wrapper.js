// The init script of `swbtools webgl-cts record` (M23 step 4a): keeps every shader compile and
// program link that a page makes. It wraps `shaderSource`, `compileShader`, `bindAttribLocation`,
// `attachShader`, `detachShader` and `linkProgram` of both WebGL context prototypes. After each
// compile and each link it reads the result itself, with the prototypes' own query methods, on
// objects that are valid (`isShader`, `isProgram`), so that it makes no GL error and the page
// sees the same return values. The record is `window.__cts` (see `webgl_cts.py`).
(() => {
  if (window.__cts) return;
  const cts = { compiles: [], links: [] };
  window.__cts = cts;
  const VERTEX = 0x8b31;
  const FRAGMENT = 0x8b30;
  const SHADER_TYPE = 0x8b4f;
  const COMPILE_STATUS = 0x8b81;
  const LINK_STATUS = 0x8b82;
  const ACTIVE_UNIFORMS = 0x8b86;
  const ACTIVE_ATTRIBUTES = 0x8b89;

  const sources = new WeakMap(); // shader -> the last source
  const lastCompile = new WeakMap(); // shader -> index in cts.compiles
  const programs = new WeakMap(); // program -> {bindings: Map}
  const keep = new Set(); // the compiled shaders, so that their objects stay the same ones

  const stateOf = (program) => {
    let state = programs.get(program);
    if (!state) {
      state = { bindings: new Map() };
      programs.set(program, state);
    }
    return state;
  };

  const stripComments = (text) =>
    text.replace(/\/\*[\s\S]*?\*\//g, ' ').replace(/\/\/[^\n]*/g, ' ');

  // The names of the fragment outputs, found by a pattern on the source (cheap, not a parser).
  const OUT_RE =
    /(?:^|[;}\s])out\s+(?:(?:highp|mediump|lowp|flat|smooth|centroid|invariant)\s+)*[A-Za-z_]\w*\s+([A-Za-z_]\w*)\s*(?:\[[^\]]*\])?\s*[;,=]/g;
  const outputNames = (source) => {
    const names = [];
    const text = stripComments(source);
    for (const m of text.matchAll(OUT_RE)) if (!names.includes(m[1])) names.push(m[1]);
    return names;
  };

  // A name longer than 256 characters (the limit of WebGL 1; WebGL 2 allows 1024) can make
  // `getUniformLocation` and `getAttribLocation` raise INVALID_VALUE; the recorder does not ask
  // for such a name ("long": true) so that it makes no error that the page does not make.
  const MAX_NAME = 256;

  const wrap = (proto, is2) => {
    const orig = {};
    for (const name of Object.getOwnPropertyNames(proto)) {
      const d = Object.getOwnPropertyDescriptor(proto, name);
      if (typeof d.value === 'function') orig[name] = d.value;
    }
    const q = (gl, name, ...args) => orig[name].call(gl, ...args);

    const reflect = (gl, program, fragmentSource) => {
      const attribs = [];
      const n = q(gl, 'getProgramParameter', program, ACTIVE_ATTRIBUTES);
      for (let i = 0; i < n; i++) {
        const a = q(gl, 'getActiveAttrib', program, i);
        if (!a) continue;
        attribs.push({
          name: a.name,
          type: a.type,
          size: a.size,
          location: a.name.length > MAX_NAME ? null : q(gl, 'getAttribLocation', program, a.name),
        });
      }
      const uniforms = [];
      const m = q(gl, 'getProgramParameter', program, ACTIVE_UNIFORMS);
      for (let i = 0; i < m; i++) {
        const u = q(gl, 'getActiveUniform', program, i);
        if (!u) continue;
        const entry = {
          name: u.name,
          type: u.type,
          size: u.size,
          location: u.name.length > MAX_NAME ? null : q(gl, 'getUniformLocation', program, u.name) !== null,
        };
        if (u.name.length > MAX_NAME) entry.long = true;
        else if (u.name.endsWith('[0]')) {
          const base = u.name.slice(0, -3);
          entry.location1 =
            u.size > 1 ? q(gl, 'getUniformLocation', program, base + '[1]') !== null : null;
          entry.locationSize =
            q(gl, 'getUniformLocation', program, base + '[' + u.size + ']') !== null;
        }
        uniforms.push(entry);
      }
      const reflection = { attribs, uniforms };
      if (is2 && fragmentSource !== null) {
        const outputs = {};
        for (const name of outputNames(fragmentSource))
          outputs[name] = name.length > MAX_NAME ? null : q(gl, 'getFragDataLocation', program, name);
        reflection.fragData = outputs;
      }
      return reflection;
    };

    const record = (name, after) => {
      const original = orig[name];
      const wrapper = function () {
        const result = original.apply(this, arguments);
        try {
          after(this, arguments, result);
        } catch (error) {
          cts.errors = (cts.errors || 0) + 1;
        }
        return result;
      };
      Object.defineProperty(wrapper, 'name', { value: name });
      Object.defineProperty(wrapper, 'length', { value: original.length });
      Object.defineProperty(proto, name, {
        value: wrapper,
        writable: true,
        configurable: true,
        enumerable: true,
      });
    };

    record('shaderSource', (gl, [shader, source]) => {
      if (shader && typeof shader === 'object') sources.set(shader, String(source));
    });
    record('compileShader', (gl, [shader]) => {
      if (!q(gl, 'isShader', shader)) return;
      const type = q(gl, 'getShaderParameter', shader, SHADER_TYPE);
      cts.compiles.push({
        stage: type === VERTEX ? 'vertex' : type === FRAGMENT ? 'fragment' : String(type),
        source: sources.has(shader) ? sources.get(shader) : '',
        status: q(gl, 'getShaderParameter', shader, COMPILE_STATUS) === true,
        log: q(gl, 'getShaderInfoLog', shader) || '',
      });
      lastCompile.set(shader, cts.compiles.length - 1);
      keep.add(shader);
    });
    // A binding that GL accepts (WebGL 2: index below MAX_VERTEX_ATTRIBS, a name that does not
    // start with gl_, webgl_ or _webgl_, at most 1024 characters of the GLSL source set). The
    // recorder does not call getError: it would clear the page's error flags.
    let maxAttribs = null;
    record('bindAttribLocation', (gl, [program, index, name]) => {
      if (!q(gl, 'isProgram', program)) return;
      if (maxAttribs === null) maxAttribs = q(gl, 'getParameter', 0x8869);
      const text = String(name);
      const valid =
        index >>> 0 < maxAttribs &&
        !/^(gl_|webgl_|_webgl_)/.test(text) && text.length <= 1024 &&
        /^[\t-\r\x20-\x7e]*$/.test(text);
      if (valid) stateOf(program).bindings.set(text, index >>> 0);
    });
    record('linkProgram', (gl, [program]) => {
      if (!q(gl, 'isProgram', program)) return;
      const state = stateOf(program);
      const shaders = [];
      let fragmentSource = null;
      for (const shader of q(gl, 'getAttachedShaders', program) || []) {
        if (!lastCompile.has(shader)) continue;
        const index = lastCompile.get(shader);
        shaders.push(index);
        if (cts.compiles[index].stage === 'fragment') fragmentSource = cts.compiles[index].source;
      }
      const status = q(gl, 'getProgramParameter', program, LINK_STATUS) === true;
      const link = {
        shaders,
        bindings: Object.fromEntries(state.bindings),
        status,
        log: q(gl, 'getProgramInfoLog', program) || '',
      };
      if (status) link.reflection = reflect(gl, program, fragmentSource);
      cts.links.push(link);
    });
  };

  if (window.WebGLRenderingContext) wrap(WebGLRenderingContext.prototype, false);
  if (window.WebGL2RenderingContext) wrap(WebGL2RenderingContext.prototype, true);
})();
